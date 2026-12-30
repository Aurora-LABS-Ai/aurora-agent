//! The statements of the reply language: `name = Part("text", [..], key: 1)`.

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Str(String),
    Num(f64),
    Bool(bool),
    List(Vec<Value>),
    /// `{ a: 1 }`, in the order written.
    Obj(Vec<(String, Value)>),
    Ref(String),
    Call(Call),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Call {
    pub name: String,
    pub args: Vec<Value>,
    /// Named options, `cols: 2`.
    pub kwargs: Vec<(String, Value)>,
}

impl Call {
    /// The first of `names` that was given.
    pub fn kw(&self, names: &[&str]) -> Option<&Value> {
        names
            .iter()
            .find_map(|name| self.kwargs.iter().find(|(k, _)| k == name))
            .map(|(_, v)| v)
    }

    /// The named option, or the argument at `at`.
    pub fn option(&self, name: &str, at: usize) -> Option<&Value> {
        self.kw(&[name]).or_else(|| self.args.get(at))
    }
}

#[derive(Debug, PartialEq)]
pub enum Fail {
    /// The text ended inside a construct: wait for the next line.
    Incomplete,
    Bad(String),
}

#[derive(Debug)]
pub struct Statement {
    /// Empty for a bare part.
    pub name: String,
    pub value: Value,
}

/// How deep brackets may nest before the line is called broken.
const MAX_DEPTH: usize = 32;

struct Reader {
    src: Vec<char>,
    i: usize,
    depth: usize,
}

fn name_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn set(map: &mut Vec<(String, Value)>, key: String, value: Value) {
    match map.iter_mut().find(|(k, _)| *k == key) {
        Some(slot) => slot.1 = value,
        None => map.push((key, value)),
    }
}

impl Reader {
    fn at(&self, offset: usize) -> Option<char> {
        self.src.get(self.i + offset).copied()
    }

    fn peek(&self) -> Option<char> {
        self.at(0)
    }

    fn skip(&mut self) {
        while self.peek().is_some_and(char::is_whitespace) {
            self.i += 1;
        }
    }

    fn name(&mut self) -> Option<String> {
        if !self
            .peek()
            .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        {
            return None;
        }
        let start = self.i;
        while self.peek().is_some_and(name_char) {
            self.i += 1;
        }
        Some(self.src[start..self.i].iter().collect())
    }

    fn string(&mut self) -> Result<String, Fail> {
        self.i += 1;
        let mut text = String::new();
        while let Some(c) = self.peek().filter(|c| *c != '"') {
            if c == '\\' && self.at(1).is_some() {
                // Only `\"`, `\\` and `\|` are escapes; `\|` stays for the row
                // splitter. Any other backslash is text (Windows paths).
                match self.at(1) {
                    Some(next @ ('"' | '\\')) => {
                        text.push(next);
                        self.i += 2;
                    }
                    Some('|') => {
                        text.push_str("\\|");
                        self.i += 2;
                    }
                    _ => {
                        text.push('\\');
                        self.i += 1;
                    }
                }
                continue;
            }
            text.push(if c == '\n' { ' ' } else { c });
            self.i += 1;
        }
        if self.peek().is_none() {
            return Err(Fail::Incomplete);
        }
        self.i += 1;
        Ok(text)
    }

    /// After an item: a comma, or the closer.
    fn separator(&mut self, close: char) -> Result<(), Fail> {
        self.skip();
        match self.peek() {
            Some(',') => {
                self.i += 1;
                self.skip();
                Ok(())
            }
            Some(c) if c != close => Err(Fail::Bad(format!(
                "expected \",\" or \"{close}\" but found \"{c}\""
            ))),
            _ => Ok(()),
        }
    }

    /// Whether the closer is here; more input is needed when there is nothing.
    fn closes(&mut self, close: char) -> Result<bool, Fail> {
        match self.peek() {
            None => Err(Fail::Incomplete),
            Some(c) if c == close => {
                self.i += 1;
                Ok(true)
            }
            Some(_) => Ok(false),
        }
    }

    fn list(&mut self) -> Result<Vec<Value>, Fail> {
        let mut out = Vec::new();
        self.skip();
        while !self.closes(']')? {
            out.push(self.value()?);
            self.separator(']')?;
        }
        Ok(out)
    }

    fn call(&mut self, name: String) -> Result<Call, Fail> {
        let (mut args, mut kwargs) = (Vec::new(), Vec::new());
        self.skip();
        while !self.closes(')')? {
            // A named option: `ident :`, not `ident::`.
            let start = self.i;
            let key = self.name().filter(|_| {
                self.skip();
                self.peek() == Some(':') && self.at(1) != Some(':')
            });
            match key {
                Some(key) => {
                    self.i += 1;
                    let value = self.value()?;
                    set(&mut kwargs, key, value);
                }
                None => {
                    self.i = start;
                    args.push(self.value()?);
                }
            }
            self.separator(')')?;
        }
        Ok(Call { name, args, kwargs })
    }

    fn object(&mut self) -> Result<Vec<(String, Value)>, Fail> {
        let mut out = Vec::new();
        self.skip();
        while !self.closes('}')? {
            let key = match self.peek() {
                Some('"') => self.string()?,
                other => self.name().ok_or_else(|| {
                    Fail::Bad(format!(
                        "expected key name in object but found \"{}\"",
                        other.unwrap_or(' ')
                    ))
                })?,
            };
            self.skip();
            match self.peek() {
                None => return Err(Fail::Incomplete),
                Some(':') => self.i += 1,
                Some(_) => return Err(Fail::Bad(format!("expected \":\" after \"{key}\""))),
            }
            let value = self.value()?;
            set(&mut out, key, value);
            self.separator('}')?;
        }
        Ok(out)
    }

    /// `-?\d+(\.\d+)?`
    fn number(&mut self) -> Option<f64> {
        let digit = |c: Option<char>| c.is_some_and(|c| c.is_ascii_digit());
        let sign = usize::from(self.peek() == Some('-'));
        if !digit(self.at(sign)) {
            return None;
        }
        let start = self.i;
        self.i += sign;
        while digit(self.peek()) {
            self.i += 1;
        }
        if self.peek() == Some('.') && digit(self.at(1)) {
            self.i += 1;
            while digit(self.peek()) {
                self.i += 1;
            }
        }
        self.src[start..self.i]
            .iter()
            .collect::<String>()
            .parse()
            .ok()
    }

    fn value(&mut self) -> Result<Value, Fail> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return Err(Fail::Bad("nested too deeply".into()));
        }
        let value = self.value_here();
        self.depth -= 1;
        value
    }

    fn value_here(&mut self) -> Result<Value, Fail> {
        self.skip();
        let Some(c) = self.peek() else {
            return Err(Fail::Incomplete);
        };
        match c {
            '"' => return Ok(Value::Str(self.string()?)),
            '[' => {
                self.i += 1;
                return Ok(Value::List(self.list()?));
            }
            '{' => {
                self.i += 1;
                return Ok(Value::Obj(self.object()?));
            }
            _ => {}
        }
        if let Some(number) = self.number() {
            return Ok(Value::Num(number));
        }
        let Some(name) = self.name() else {
            return Err(Fail::Bad(format!("unexpected \"{c}\"")));
        };
        if self.peek() == Some('(') {
            self.i += 1;
            return Ok(Value::Call(self.call(name)?));
        }
        Ok(match name.as_str() {
            "true" => Value::Bool(true),
            "false" => Value::Bool(false),
            _ => Value::Ref(name),
        })
    }
}

/// `name = Part(…)`, or a bare part.
pub fn read_statement(text: &str) -> Result<Statement, Fail> {
    let mut reader = Reader {
        src: text.chars().collect(),
        i: 0,
        depth: 0,
    };
    reader.skip();
    let name = reader.name().filter(|_| {
        reader.skip();
        reader.peek() == Some('=') && reader.at(1) != Some('=')
    });
    match name {
        Some(_) => reader.i += 1,
        None => reader.i = 0,
    }
    let value = reader.value()?;
    let rest: String = reader.src[reader.i..].iter().collect();
    let rest = rest.trim();
    let rest = rest.strip_suffix(';').unwrap_or(rest);
    if !rest.is_empty() {
        let head: String = rest.chars().take(20).collect();
        return Err(Fail::Bad(format!("unexpected \"{head}\" after the part")));
    }
    Ok(Statement {
        name: name.unwrap_or_default(),
        value,
    })
}
