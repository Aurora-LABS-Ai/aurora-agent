//! Live values (today's `live.ts` and `format.ts`): printing numbers, filling
//! `{formula}` in text, and sampling a curve.

use std::collections::HashMap;

use crate::formula::{self, Expr};

/// What a value shows while the line that defines it has not arrived yet.
const WAITING: &str = "…";
/// What it shows once the page is finished and it still cannot be worked out.
const FAILED: &str = "?";

const CURRENCIES: [&str; 5] = ["$", "£", "€", "¥", "₹"];

/// A format split into its unit, its decimals, and whether a gain shows "+".
#[derive(Debug, PartialEq)]
pub struct Format<'a> {
    pub unit: Option<&'a str>,
    pub places: Option<usize>,
    pub signed: bool,
}

pub fn read_format(format: &str) -> Format<'_> {
    let mut rest = format.trim();
    let signed = rest.starts_with('+');
    if signed {
        rest = rest[1..].trim();
    }
    let mut places = None;
    let mut chars = rest.chars().rev();
    if let Some(last) = chars.next().filter(char::is_ascii_digit) {
        if chars.next().is_none_or(char::is_whitespace) {
            places = last.to_digit(10).map(|d| d as usize);
            rest = rest[..rest.len() - 1].trim();
        }
    }
    Format {
        unit: (!rest.is_empty()).then_some(rest),
        places,
        signed,
    }
}

/// A size written with thousands commas and between `min` and `max` decimals,
/// halves rounded up, as `toLocaleString("en-US")` does it.
fn plain(value: f64, places: Option<usize>) -> String {
    let (min, max) = (places.unwrap_or(0), places.unwrap_or(2));
    let shortest = format!("{}", value.abs());
    let (whole, fraction) = shortest.split_once('.').unwrap_or((&shortest, ""));
    let mut digits: Vec<u8> = whole.bytes().chain(fraction.bytes().take(max)).collect();
    while digits.len() < whole.len() + max {
        digits.push(b'0');
    }
    let mut point = whole.len();
    if fraction.as_bytes().get(max).is_some_and(|d| *d >= b'5') {
        let mut at = digits.len();
        loop {
            if at == 0 {
                digits.insert(0, b'1');
                point += 1;
                break;
            }
            at -= 1;
            if digits[at] == b'9' {
                digits[at] = b'0';
            } else {
                digits[at] += 1;
                break;
            }
        }
    }
    let mut out = String::new();
    for (at, digit) in digits[..point].iter().enumerate() {
        if at > 0 && (point - at) % 3 == 0 {
            out.push(',');
        }
        out.push(char::from(*digit));
    }
    let mut end = digits.len();
    while end > point + min && digits[end - 1] == b'0' {
        end -= 1;
    }
    if end > point {
        out.push('.');
        out.extend(digits[point..end].iter().map(|d| char::from(*d)));
    }
    out
}

/// A quantity and its unit the way the page prints them.
fn quantity(value: f64, unit: Option<&str>, places: Option<usize>) -> String {
    let sign = if value < 0.0 { "−" } else { "" };
    let size = value.abs();
    let Some(unit) = unit else {
        return format!("{sign}{}", plain(size, places));
    };
    if CURRENCIES.contains(&unit) {
        return format!("{sign}{unit}{}", plain(size, places.or(Some(2))));
    }
    let larger = match unit {
        "g" => Some("kg"),
        "ml" => Some("L"),
        _ => None,
    };
    if let Some(larger) = larger {
        return if size >= 1000.0 {
            format!(
                "{sign}{} {larger}",
                plain(size / 1000.0, places.or(Some(1)))
            )
        } else {
            format!(
                "{sign}{} {unit}",
                plain(formula::round_half_up(size), places)
            )
        };
    }
    if unit == "min" && size >= 60.0 {
        let total = formula::round_half_up(size) as u64;
        let (hours, minutes) = (total / 60, total % 60);
        return if minutes > 0 {
            format!("{sign}{hours} h {minutes} min")
        } else {
            format!("{sign}{hours} h")
        };
    }
    if unit == "%" {
        return format!("{sign}{}%", plain(size, places));
    }
    let word = match unit.split_once('/') {
        Some((one, many)) if !one.is_empty() => {
            if size == 1.0 {
                one
            } else {
                many
            }
        }
        _ => unit,
    };
    format!("{sign}{} {word}", plain(size, places))
}

/// A number the way a layout prints it: `$300,851.00`, `+$170,851`, `56.8%`.
pub fn format_live(value: f64, format: &str) -> String {
    let format = read_format(format);
    let text = quantity(value, format.unit, format.places);
    if format.signed && value > 0.0 {
        format!("+{text}")
    } else {
        text
    }
}

/// Parse a whole formula: nothing may be left over.
fn whole_formula(formula: &str) -> Result<Expr, String> {
    let (expr, end) = formula::parse(formula)?;
    let rest = formula[end..].trim();
    if rest.is_empty() {
        Ok(expr)
    } else {
        let head: String = rest.chars().take(16).collect();
        Err(format!("\"{head}\" is not part of a formula"))
    }
}

/// Work a formula out, or say why not.
pub fn evaluate_formula(text: &str, scope: &HashMap<String, f64>) -> Result<f64, String> {
    formula::evaluate(&whole_formula(text)?, scope)
}

/// Replace every `{formula}` and `{formula : format}`. Braces that hold no
/// formula, and anything in `code`, stay as written.
pub fn fill_templates(
    text: &str,
    scope: &HashMap<String, f64>,
    problems: &mut Vec<String>,
    closed: bool,
) -> String {
    if !text.contains('{') {
        return text.to_string();
    }
    let mut out = String::new();
    let mut i = 0;
    while let Some(ch) = text[i..].chars().next() {
        if ch == '`' {
            let Some(close) = text[i + 1..].find('`').map(|c| c + i + 1) else {
                break;
            };
            out.push_str(&text[i..=close]);
            i = close + 1;
            continue;
        }
        if ch != '{' {
            out.push(ch);
            i += ch.len_utf8();
            continue;
        }
        let Some(close) = text[i + 1..].find('}').map(|c| c + i + 1) else {
            break;
        };
        let inner = &text[i + 1..close];
        let (formula, format) = inner.split_once(':').unwrap_or((inner, ""));
        match whole_formula(formula.trim()) {
            // Not a formula: text that happens to use braces.
            Err(_) => out.push_str(&text[i..=close]),
            Ok(expr) => match formula::evaluate(&expr, scope) {
                Ok(value) => out.push_str(&format_live(value, format)),
                Err(error) => {
                    if closed {
                        problems.push(format!("{{{}}} — {error}", inner.trim()));
                    }
                    out.push_str(if closed { FAILED } else { WAITING });
                }
            },
        }
        i = close + 1;
    }
    out.push_str(&text[i..]);
    out
}

/// The first number in a field: `$130,000.00` → 130000.
pub fn read_number(field: &str) -> Option<f64> {
    let start = field.find(|c: char| c.is_ascii_digit())?;
    let negative = field[..start].ends_with('-') || field[..start].ends_with('−');
    let mut number = String::from(if negative { "-" } else { "" });
    let mut rest = field[start..].chars().peekable();
    while let Some(c) = rest.peek().copied() {
        if c.is_ascii_digit() {
            number.push(c);
        } else if c != ',' {
            break;
        }
        rest.next();
    }
    if rest.next() == Some('.') && rest.peek().is_some_and(char::is_ascii_digit) {
        number.push('.');
        number.extend(rest.take_while(char::is_ascii_digit));
    }
    number.parse().ok().filter(|n: &f64| n.is_finite())
}

/// One point of a curve. `y` is `None` where the formula has no value.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point {
    pub x: f64,
    pub y: Option<f64>,
}

/// Most samples a curve is drawn from.
const MAX_SAMPLES: f64 = 120.0;
/// A whole-number axis this short is sampled at each whole number.
const MAX_WHOLE_STEPS: f64 = 60.0;

#[derive(Debug)]
pub struct Sampled {
    pub points: Vec<Point>,
    pub whole: bool,
    /// Samples per whole number on a whole axis, else 1.
    pub stride: usize,
}

/// A curve's points across `from..=to`, with `x` taking each sampled value.
pub fn sample_curve(
    text: &str,
    from: f64,
    to: f64,
    scope: &HashMap<String, f64>,
) -> Result<Sampled, String> {
    let expr = whole_formula(text)?;
    let whole = from.fract() == 0.0 && to.fract() == 0.0 && to - from <= MAX_WHOLE_STEPS;
    let stride = if whole {
        (MAX_SAMPLES / (to - from)).ceil().max(1.0) as usize
    } else {
        1
    };
    let steps = if whole {
        (to - from) as usize * stride
    } else {
        MAX_SAMPLES as usize
    };
    let mut local = scope.clone();
    let mut unknown = None;
    let points: Vec<Point> = (0..=steps)
        .map(|step| {
            // Every `stride`-th sample lands exactly on a whole number.
            let x = if whole {
                from + (step / stride) as f64 + (step % stride) as f64 / stride as f64
            } else {
                from + (to - from) * step as f64 / steps as f64
            };
            local.insert("x".into(), x);
            let y = match formula::evaluate(&expr, &local) {
                Ok(y) => Some(y),
                Err(error) => {
                    // A name nothing defines fails at every x.
                    if error.starts_with("nothing in this box") {
                        unknown = Some(error);
                    }
                    None
                }
            };
            Point { x, y }
        })
        .collect();
    match unknown {
        Some(error) if points.iter().all(|p| p.y.is_none()) => Err(error),
        _ => Ok(Sampled {
            points,
            whole,
            stride,
        }),
    }
}
