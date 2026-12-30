//! The small arithmetic language of live layouts (today's answer-box
//! `expression.ts`). Parsed and evaluated here; the only things it can name
//! are declared inputs, the functions below and three constants.

use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq)]
enum Op {
    Add,
    Sub,
    Mul,
    Div,
    Pow,
    Lt,
    Gt,
    Le,
    Ge,
    Eq,
    Ne,
    Open,
    Close,
    Comma,
}

impl Op {
    fn text(self) -> &'static str {
        match self {
            Op::Add => "+",
            Op::Sub => "-",
            Op::Mul => "*",
            Op::Div => "/",
            Op::Pow => "^",
            Op::Lt => "<",
            Op::Gt => ">",
            Op::Le => "<=",
            Op::Ge => ">=",
            Op::Eq => "==",
            Op::Ne => "!=",
            Op::Open => "(",
            Op::Close => ")",
            Op::Comma => ",",
        }
    }
}

#[derive(Debug, Clone)]
pub enum Expr {
    Num(f64),
    Ref(String),
    Neg(Box<Expr>),
    Bin(OpKind, Box<Expr>, Box<Expr>),
    Call(&'static str, Vec<Expr>),
}

/// A binary operator. Kept apart from the punctuation tokens.
#[derive(Debug, Clone, Copy)]
pub struct OpKind(Op);

#[derive(Debug, Clone)]
enum Token<'a> {
    Num(f64),
    Name(&'a str),
    Op(Op),
}

/// Name, fewest and most values.
const FUNCTIONS: [(&str, usize, usize); 22] = [
    ("round", 1, 2),
    ("ceil", 1, 1),
    ("floor", 1, 1),
    ("abs", 1, 1),
    ("min", 1, 32),
    ("max", 1, 32),
    ("sqrt", 1, 1),
    ("pow", 2, 2),
    ("exp", 1, 1),
    ("ln", 1, 1),
    ("log", 1, 1),
    ("log2", 1, 1),
    ("sin", 1, 1),
    ("cos", 1, 1),
    ("tan", 1, 1),
    ("asin", 1, 1),
    ("acos", 1, 1),
    ("atan", 1, 1),
    ("sign", 1, 1),
    ("mod", 2, 2),
    ("clamp", 3, 3),
    ("if", 3, 3),
];

struct Parser<'a> {
    text: &'a str,
    at: usize,
    peeked: Option<Option<(Token<'a>, usize)>>,
    /// Where the last token that belongs to the formula ended.
    consumed: usize,
}

fn name_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

impl<'a> Parser<'a> {
    fn read(&mut self) -> Option<(Token<'a>, usize)> {
        let bytes = self.text.as_bytes();
        while matches!(bytes.get(self.at), Some(b' ' | b'\t')) {
            self.at += 1;
        }
        let at = self.at;
        let ch = *bytes.get(at)?;
        let digit = |i: usize| bytes.get(i).is_some_and(u8::is_ascii_digit);
        if ch.is_ascii_digit() || (ch == b'.' && digit(at + 1)) {
            let mut end = at;
            while digit(end) || (end > at && bytes.get(end) == Some(&b'_')) {
                end += 1;
            }
            if bytes.get(end) == Some(&b'.') && digit(end + 1) {
                end += 1;
                while digit(end) {
                    end += 1;
                }
            }
            self.at = end;
            let number = self.text[at..end].replace('_', "").parse().unwrap_or(f64::NAN);
            return Some((Token::Num(number), end));
        }
        if ch.is_ascii_alphabetic() || ch == b'_' {
            let mut end = at;
            while bytes.get(end).copied().is_some_and(name_byte) {
                end += 1;
            }
            self.at = end;
            return Some((Token::Name(&self.text[at..end]), end));
        }
        let (op, len) = match (ch, bytes.get(at + 1)) {
            (b'<', Some(b'=')) => (Op::Le, 2),
            (b'>', Some(b'=')) => (Op::Ge, 2),
            (b'=', Some(b'=')) => (Op::Eq, 2),
            (b'!', Some(b'=')) => (Op::Ne, 2),
            (b'+', _) => (Op::Add, 1),
            (b'-', _) => (Op::Sub, 1),
            (b'*', _) => (Op::Mul, 1),
            (b'/', _) => (Op::Div, 1),
            (b'^', _) => (Op::Pow, 1),
            (b'<', _) => (Op::Lt, 1),
            (b'>', _) => (Op::Gt, 1),
            (b'(', _) => (Op::Open, 1),
            (b')', _) => (Op::Close, 1),
            (b',', _) => (Op::Comma, 1),
            _ => return None,
        };
        self.at += len;
        Some((Token::Op(op), self.at))
    }

    fn peek(&mut self) -> Option<(Token<'a>, usize)> {
        if self.peeked.is_none() {
            let token = self.read();
            self.peeked = Some(token);
        }
        self.peeked.clone().flatten()
    }

    fn next(&mut self) -> Option<(Token<'a>, usize)> {
        let token = self.peek();
        self.peeked = None;
        token
    }

    fn peek_op(&mut self) -> Option<Op> {
        match self.peek() {
            Some((Token::Op(op), _)) => Some(op),
            _ => None,
        }
    }

    fn call(&mut self, name: &str) -> Result<Expr, String> {
        let mut args = Vec::new();
        if self.peek_op() == Some(Op::Close) {
            if let Some((_, end)) = self.next() {
                self.consumed = end;
            }
        } else {
            loop {
                args.push(self.comparison()?);
                let Some((separator, end)) = self.next() else {
                    return Err(format!("{name}( is never closed"));
                };
                self.consumed = end;
                match separator {
                    Token::Op(Op::Close) => break,
                    Token::Op(Op::Comma) => {}
                    _ => return Err(format!("expected \",\" or \")\" in {name}(…)")),
                }
            }
        }
        let Some(&(known, min, max)) = FUNCTIONS.iter().find(|(f, ..)| *f == name) else {
            return Err(format!("\"{name}\" is not a function here (there is round, ceil, floor, min, max, abs, sqrt, if and the usual maths ones)"));
        };
        if args.len() < min || args.len() > max {
            let takes = if min == max {
                min.to_string()
            } else {
                format!("{min} to {max}")
            };
            return Err(format!("{name}() takes {takes} values"));
        }
        Ok(Expr::Call(known, args))
    }

    fn primary(&mut self) -> Result<Expr, String> {
        let Some((token, end)) = self.next() else {
            return Err("the formula ends too early".into());
        };
        self.consumed = end;
        match token {
            Token::Num(n) if n.is_finite() => Ok(Expr::Num(n)),
            Token::Num(_) => Err("a number could not be read".into()),
            Token::Name(name) => {
                if self.peek_op() != Some(Op::Open) {
                    return Ok(Expr::Ref(name.to_string()));
                }
                if let Some((_, end)) = self.next() {
                    self.consumed = end;
                }
                self.call(name)
            }
            Token::Op(Op::Open) => {
                let inner = self.comparison()?;
                match self.next() {
                    Some((Token::Op(Op::Close), end)) => {
                        self.consumed = end;
                        Ok(inner)
                    }
                    _ => Err("a ( is never closed".into()),
                }
            }
            Token::Op(op) => Err(format!("unexpected \"{}\"", op.text())),
        }
    }

    // `2 ^ 3 ^ 2` is 2 ^ (3 ^ 2), and `-x ^ 2` is -(x ^ 2).
    fn power(&mut self) -> Result<Expr, String> {
        let base = self.primary()?;
        if self.peek_op() != Some(Op::Pow) {
            return Ok(base);
        }
        self.next();
        let exponent = self.unary()?;
        Ok(Expr::Bin(OpKind(Op::Pow), base.into(), exponent.into()))
    }

    fn unary(&mut self) -> Result<Expr, String> {
        match self.peek_op() {
            Some(op @ (Op::Add | Op::Sub)) => {
                if let Some((_, end)) = self.next() {
                    self.consumed = end;
                }
                let arg = self.unary()?;
                Ok(if op == Op::Sub {
                    Expr::Neg(arg.into())
                } else {
                    arg
                })
            }
            _ => self.power(),
        }
    }

    fn chain(
        &mut self,
        ops: [Op; 2],
        next: fn(&mut Self) -> Result<Expr, String>,
    ) -> Result<Expr, String> {
        let mut left = next(self)?;
        while let Some(op) = self.peek_op().filter(|op| ops.contains(op)) {
            self.next();
            left = Expr::Bin(OpKind(op), left.into(), next(self)?.into());
        }
        Ok(left)
    }

    fn additive(&mut self) -> Result<Expr, String> {
        self.chain([Op::Add, Op::Sub], |p| {
            p.chain([Op::Mul, Op::Div], Self::unary)
        })
    }

    // One comparison, not a chain.
    fn comparison(&mut self) -> Result<Expr, String> {
        let left = self.additive()?;
        match self.peek_op() {
            Some(op @ (Op::Lt | Op::Gt | Op::Le | Op::Ge | Op::Eq | Op::Ne)) => {
                self.next();
                let right = self.additive()?;
                Ok(Expr::Bin(OpKind(op), left.into(), right.into()))
            }
            _ => Ok(left),
        }
    }
}

/// Read one formula from the start of `text` and say where it stopped.
pub fn parse(text: &str) -> Result<(Expr, usize), String> {
    let mut parser = Parser {
        text,
        at: 0,
        peeked: None,
        consumed: 0,
    };
    let expr = parser.comparison()?;
    Ok((expr, parser.consumed))
}

fn run(node: &Expr, scope: &HashMap<String, f64>) -> Result<f64, String> {
    Ok(match node {
        Expr::Num(n) => *n,
        Expr::Ref(name) => match (scope.get(name), name.as_str()) {
            (Some(value), _) => *value,
            (None, "pi") => std::f64::consts::PI,
            (None, "tau") => std::f64::consts::TAU,
            (None, "e") => std::f64::consts::E,
            (None, _) => return Err(format!("nothing in this box is called \"{name}\"")),
        },
        Expr::Neg(arg) => -run(arg, scope)?,
        Expr::Bin(OpKind(op), left, right) => {
            let (l, r) = (run(left, scope)?, run(right, scope)?);
            let truth = |b: bool| f64::from(u8::from(b));
            match op {
                Op::Add => l + r,
                Op::Sub => l - r,
                Op::Mul => l * r,
                Op::Pow => l.powf(r),
                Op::Lt => truth(l < r),
                Op::Gt => truth(l > r),
                Op::Le => truth(l <= r),
                Op::Ge => truth(l >= r),
                Op::Eq => truth(l == r),
                Op::Ne => truth(l != r),
                _ if r == 0.0 => return Err("divides by zero".into()),
                _ => l / r,
            }
        }
        Expr::Call(name, args) => {
            // Only the side `if` picks is worked out.
            if *name == "if" {
                let pick = if run(&args[0], scope)? != 0.0 { 1 } else { 2 };
                return run(&args[pick], scope);
            }
            let v = args
                .iter()
                .map(|a| run(a, scope))
                .collect::<Result<Vec<_>, _>>()?;
            apply(name, &v)
        }
    })
}

/// JavaScript's `Math.round`: halves go up.
pub(crate) fn round_half_up(value: f64) -> f64 {
    (value + 0.5).floor()
}

fn apply(name: &str, v: &[f64]) -> f64 {
    let a = v[0];
    let extreme = |pick: fn(f64, f64) -> f64| {
        v.iter().copied().fold(a, |m, n| {
            if m.is_nan() || n.is_nan() {
                f64::NAN
            } else {
                pick(m, n)
            }
        })
    };
    match name {
        "round" => {
            let places = v.get(1).copied().unwrap_or(0.0).trunc().clamp(0.0, 10.0);
            let factor = 10f64.powf(places);
            round_half_up(a * factor) / factor
        }
        "ceil" => a.ceil(),
        "floor" => a.floor(),
        "abs" => a.abs(),
        "min" => extreme(f64::min),
        "max" => extreme(f64::max),
        "sqrt" => a.sqrt(),
        "pow" => a.powf(v[1]),
        "exp" => a.exp(),
        "ln" => a.ln(),
        "log" => a.log10(),
        "log2" => a.log2(),
        "sin" => a.sin(),
        "cos" => a.cos(),
        "tan" => a.tan(),
        "asin" => a.asin(),
        "acos" => a.acos(),
        "atan" => a.atan(),
        "sign" if a == 0.0 => a,
        "sign" => a.signum(),
        "mod" => a - v[1] * (a / v[1]).floor(),
        "clamp" => v[2].min(v[1].max(a)),
        _ => f64::NAN,
    }
}

/// Run a formula. An unknown name or a result that is not a number is an error.
pub fn evaluate(expr: &Expr, scope: &HashMap<String, f64>) -> Result<f64, String> {
    let result = run(expr, scope)?;
    if result.is_finite() {
        Ok(result)
    } else {
        Err("the result is not a number".into())
    }
}
