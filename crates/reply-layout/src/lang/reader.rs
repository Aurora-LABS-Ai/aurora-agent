//! Following names to their values, and reading a value as what a part wants.

use std::collections::{HashMap, HashSet};

use super::expr::{Call, Statement, Value};
use super::model::Input;
use crate::live::fill_templates;

const MAX_REF_DEPTH: usize = 8;

pub(super) struct Reader {
    pub problems: Vec<String>,
    /// Name and value, in the order first written.
    env: Vec<(String, Value)>,
    index: HashMap<String, usize>,
    used: HashSet<String>,
    /// The fence is closed: a name that never arrived is now a fault.
    pub closed: bool,
    /// Input and `Calc` values by name.
    pub scope: HashMap<String, f64>,
    /// The page has an input or a `Calc`: its text is searched for formulas.
    pub live: bool,
    pub inputs: Vec<Input>,
}

impl Reader {
    pub fn new(statements: &[Statement], closed: bool) -> Self {
        let mut reader = Reader {
            problems: Vec::new(),
            env: Vec::new(),
            index: HashMap::new(),
            used: HashSet::new(),
            closed,
            scope: HashMap::new(),
            live: false,
            inputs: Vec::new(),
        };
        for s in statements.iter().filter(|s| !s.name.is_empty()) {
            match reader.index.get(&s.name) {
                Some(&at) => reader.env[at].1 = s.value.clone(),
                None => {
                    reader.index.insert(s.name.clone(), reader.env.len());
                    reader.env.push((s.name.clone(), s.value.clone()));
                }
            }
        }
        reader
    }

    pub fn problem(&mut self, text: impl Into<String>) {
        self.problems.push(text.into());
    }

    pub fn has(&self, name: &str) -> bool {
        self.index.contains_key(name)
    }

    pub fn input(&self, id: &str) -> Option<&Input> {
        self.inputs.iter().find(|i| i.id == id)
    }

    pub fn mark_used(&mut self, name: &str) {
        self.used.insert(name.to_string());
    }

    /// Follow names to the value they stand for. `None` while it has not
    /// arrived.
    pub fn resolve(&mut self, value: Option<&Value>) -> Option<Value> {
        let mut value = value?.clone();
        let mut depth = 0;
        while let Value::Ref(name) = value {
            if depth > MAX_REF_DEPTH {
                self.problem(format!("{name} — names refer to each other in a loop"));
                return None;
            }
            self.mark_used(&name);
            let Some(&at) = self.index.get(&name) else {
                if self.closed {
                    self.problem(format!("{name} — used but never written"));
                }
                return None;
            };
            value = self.env[at].1.clone();
            depth += 1;
        }
        Some(value)
    }

    /// Text as written: nothing in it is worked out.
    pub fn raw(&mut self, value: Option<&Value>) -> Option<String> {
        match self.resolve(value)? {
            Value::Str(s) => Some(s),
            Value::Num(n) => Some(n.to_string()),
            Value::Bool(b) => Some(b.to_string()),
            _ => None,
        }
    }

    /// Text for the page: on a live page every `{formula}` is filled in.
    pub fn text(&mut self, value: Option<&Value>) -> Option<String> {
        let text = self.raw(value)?;
        Some(if self.live {
            fill_templates(&text, &self.scope, &mut self.problems, self.closed)
        } else {
            text
        })
    }

    /// Text, and nothing when it is empty.
    pub fn words(&mut self, value: Option<&Value>) -> Option<String> {
        self.text(value).filter(|t| !t.is_empty())
    }

    pub fn number(&mut self, value: Option<&Value>) -> Option<f64> {
        match self.resolve(value)? {
            Value::Num(n) => Some(n),
            Value::Bool(b) => Some(f64::from(u8::from(b))),
            Value::Str(s) => s.trim().parse().ok().filter(|n: &f64| n.is_finite()),
            _ => None,
        }
    }

    /// `true`/`false`, 1/0, or the words for them.
    pub fn bool(&mut self, value: Option<&Value>) -> Option<bool> {
        match self.resolve(value)? {
            Value::Bool(b) => Some(b),
            Value::Num(n) => Some(n != 0.0),
            Value::Str(s) => match s.trim().to_lowercase().as_str() {
                "true" | "yes" | "1" => Some(true),
                "false" | "no" | "0" => Some(false),
                _ => None,
            },
            _ => None,
        }
    }

    pub fn object(&mut self, value: Option<&Value>) -> Option<Vec<(String, Value)>> {
        match self.resolve(value)? {
            Value::Obj(map) => Some(map),
            _ => None,
        }
    }

    pub fn list(&mut self, value: Option<&Value>) -> Option<Vec<Value>> {
        match self.resolve(value)? {
            Value::List(items) => Some(items),
            _ => None,
        }
    }

    /// The `name(…)` items of a list.
    pub fn calls(&mut self, value: Option<&Value>, name: &str, place: &str) -> Vec<Call> {
        let mut out = Vec::new();
        for item in self.list(value).unwrap_or_default() {
            match self.resolve(Some(&item)) {
                Some(Value::Call(call)) if call.name == name => out.push(call),
                Some(_) => self.problem(format!("{place} — expects {name}(…) items")),
                None => {}
            }
        }
        out
    }

    /// Rows of a part, each `"a | b"`; `filled` works formulas out.
    pub fn rows(&mut self, value: Option<&Value>, filled: bool) -> Vec<String> {
        let mut rows = Vec::new();
        for item in self.list(value).unwrap_or_default() {
            let row = if filled {
                self.text(Some(&item))
            } else {
                self.raw(Some(&item))
            };
            if let Some(row) = row.filter(|r| !r.trim().is_empty()) {
                rows.push(row.replace('\n', " "));
            }
        }
        rows
    }

    /// The title is optional: `Facts([…])` is `Facts("", […])`. Returns the
    /// title, the list, and where the arguments after the list start.
    pub fn titled<'c>(&mut self, args: &'c [Value]) -> (String, Option<&'c Value>, usize) {
        if let Some(Value::List(_)) = self.resolve(args.first()) {
            return (String::new(), args.first(), 1);
        }
        let title = self.text(args.first()).unwrap_or_default();
        (title, args.get(1), 2)
    }

    pub fn unused(&self) -> Vec<&str> {
        self.env
            .iter()
            .map(|(name, _)| name.as_str())
            .filter(|name| *name != "root" && !self.used.contains(*name))
            .collect()
    }
}
