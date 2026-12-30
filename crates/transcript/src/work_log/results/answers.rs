//! Tools whose answer is data for the model, written out for a person: the code
//! index (`code`), the Terminal panel (`terminal`) and the tool finder. The words
//! are today's (`tool-result.ts`); a shape not known here is left to `plain.rs`.

use serde_json::Value;

use super::{json, string};
use crate::work_log::model::Call;

fn rows<'a>(value: &'a Value, key: &str) -> Vec<&'a Value> {
    value.get(key).and_then(Value::as_array).into_iter().flatten().filter(|v| v.is_object()).collect()
}

fn number(value: &Value, key: &str) -> u64 {
    value.get(key).and_then(Value::as_u64).unwrap_or(0)
}

fn count(n: u64, one: &str) -> String {
    format!("{n} {one}{}", if n == 1 { "" } else { "s" })
}

fn at(value: &Value) -> String {
    format!("{}:{}", string(value, "file").unwrap_or("?"), number(value, "line"))
}

pub(super) fn text(call: &Call) -> Option<String> {
    let result = json(call.result.as_deref())?;
    match call.tool.as_str() {
        "code" => code(&result),
        "terminal" => terminal(&result),
        "tool_search" => tools(&result),
        _ => None,
    }
    .filter(|text| !text.trim().is_empty())
}

fn code(answer: &Value) -> Option<String> {
    let op = string(answer, "op")?;
    // Several names in one call: one answer after the other.
    let several = rows(answer, "results");
    if op != "search" && !several.is_empty() {
        let parts: Vec<String> = several
            .iter()
            .map(|one| {
                let words = code_one(op, one).unwrap_or_else(|| string(one, "message").unwrap_or("No answer").to_string());
                format!("{}\n{words}", string(one, "name").unwrap_or("?"))
            })
            .collect();
        return Some(parts.join("\n\n"));
    }
    code_one(op, answer)
}

fn code_one(op: &str, answer: &Value) -> Option<String> {
    let mut lines: Vec<String> = Vec::new();
    match op {
        "search" => {
            for hit in rows(answer, "results") {
                let cut = if hit.get("truncated") == Some(&Value::Bool(true)) { " (excerpt)" } else { "" };
                lines.push(format!(
                    "{}:{}-{}{cut}\n{}\n",
                    string(hit, "path").unwrap_or("?"),
                    number(hit, "startLine"),
                    number(hit, "endLine"),
                    string(hit, "text").unwrap_or_default()
                ));
            }
            for skipped in rows(answer, "skippedFiles") {
                lines.push(format!(
                    "Skipped {}: {}",
                    string(skipped, "path").unwrap_or("?"),
                    string(skipped, "reason").unwrap_or("unavailable")
                ));
            }
        }
        "definition" => {
            let found = rows(answer, "definitions");
            if found.is_empty() {
                return Some("Not defined here".into());
            }
            for one in found {
                lines.push(format!(
                    "{} {}\n  {}",
                    string(one, "kind").unwrap_or_default(),
                    string(one, "symbol").unwrap_or_default(),
                    at(one)
                ));
            }
        }
        "usages" if answer.get("resolved") == Some(&Value::Bool(false)) => {
            for one in rows(answer, "candidates") {
                lines.push(format!(
                    "{}  ({})\n  {}",
                    string(one, "symbol").unwrap_or_default(),
                    count(number(one, "callers"), "caller"),
                    at(one)
                ));
            }
            if lines.is_empty() {
                lines.extend(string(answer, "message").map(str::to_string));
            } else {
                lines.insert(0, "Ambiguous. It could be:".into());
            }
        }
        "usages" => {
            // A large answer kept in a file has only its beginning here.
            answer.get("totalUsages")?;
            let total = number(answer, "totalUsages");
            if total == 0 {
                return Some("Nothing uses it".into());
            }
            lines.push(format!("{} in {}", count(total, "use"), count(number(answer, "acrossFiles"), "file")));
            for kind in rows(answer, "coupling") {
                lines.push(format!("{}  {}", number(kind, "count"), string(kind, "kind").unwrap_or_default()));
            }
            lines.push(String::new());
            for user in rows(answer, "usedBy") {
                let file = string(user, "file").map(|file| format!("  {file}")).unwrap_or_default();
                lines.push(format!("{}  ×{}{file}", string(user, "caller").unwrap_or_default(), number(user, "count").max(1)));
            }
        }
        "outline" => {
            for one in rows(answer, "outline") {
                lines.push(format!(
                    "{:>5}  {} {}",
                    number(one, "line"),
                    string(one, "kind").unwrap_or_default(),
                    string(one, "symbol").unwrap_or_default()
                ));
            }
            for file in rows(answer, "byFile") {
                lines.push(format!("{}  {}", string(file, "file").unwrap_or("?"), count(number(file, "symbols"), "symbol")));
            }
        }
        "modules" => {
            for one in rows(answer, "mostDependedOn") {
                lines.push(format!(
                    "in {:>4}  out {:>4}   {}",
                    number(one, "fanIn"),
                    number(one, "fanOut"),
                    string(one, "name").unwrap_or_default()
                ));
            }
            for cycle in rows(answer, "cycles") {
                let members: Vec<&str> =
                    cycle.get("members").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).collect();
                lines.push(format!("cycle: {}", members.join(" → ")));
            }
        }
        _ => return None,
    }
    (!lines.is_empty()).then(|| lines.join("\n"))
}

fn terminal(answer: &Value) -> Option<String> {
    if answer.get("success") == Some(&Value::Bool(false)) {
        return string(answer, "error").map(str::to_string);
    }
    if let Some(open) = answer.get("terminals").and_then(Value::as_array) {
        if open.is_empty() {
            return Some("No terminal is open".into());
        }
        let lines: Vec<String> = open
            .iter()
            .map(|one| {
                let title = string(one, "title").or_else(|| string(one, "id")).unwrap_or("terminal");
                let by = if string(one, "startedBy") == Some("agent") { " · agent" } else { "" };
                let ended = if one.get("running") == Some(&Value::Bool(false)) { " (exited)" } else { "" };
                format!("{title}{by}{ended}")
            })
            .collect();
        return Some(lines.join("\n"));
    }
    string(answer, "output").or_else(|| string(answer, "message")).map(str::to_string)
}

fn tools(answer: &Value) -> Option<String> {
    let found = rows(answer, "tools");
    let mut lines: Vec<String> = found
        .iter()
        .map(|tool| {
            let words = string(tool, "description").and_then(|d| d.lines().next()).unwrap_or_default();
            format!("{}\n  {}", string(tool, "name").unwrap_or("?"), words)
        })
        .collect();
    let missing: Vec<&str> = answer.get("not_found").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).collect();
    if !missing.is_empty() {
        lines.push(format!("Not found: {}", missing.join(", ")));
    }
    if lines.is_empty() {
        lines.push("No tool matched".into());
    }
    Some(lines.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::text;
    use crate::work_log::model::Call;

    fn read(tool: &str, result: &str) -> Option<String> {
        text(&Call { tool: tool.into(), result: Some(result.into()), ..Call::default() })
    }

    /// The shapes are the engine's own, as saved in real chats.
    #[test]
    fn the_code_index_is_told_in_words() {
        let usages = r#"{"op":"usages","names":["Draw"],"success":true,"results":[{"name":"Draw","op":"usages","resolved":true,"totalUsages":3,"acrossFiles":1,"coupling":[{"count":3,"kind":"call"}],"usedBy":[{"caller":"main","count":3,"file":"a.rs"}]}]}"#;
        assert_eq!(read("code", usages).unwrap(), "Draw\n3 uses in 1 file\n3  call\n\nmain  ×3  a.rs");
        let defined = r#"{"op":"definition","definitions":[{"kind":"fn","symbol":"run","file":"b.rs","line":7}]}"#;
        assert_eq!(read("code", defined).unwrap(), "fn run\n  b.rs:7");
        let outline = r#"{"op":"outline","symbols":1,"outline":[{"line":12,"kind":"struct","symbol":"Rail"}]}"#;
        assert_eq!(read("code", outline).unwrap(), "   12  struct Rail");
        // A large answer that was put in a file is left to the plain view.
        assert_eq!(read("code", r#"{"op":"usages","fullResult":"x.json","preview":"{"}"#), None);
    }

    #[test]
    fn a_terminal_shows_its_screen_and_the_finder_its_tools() {
        assert_eq!(read("terminal", r#"{"success":true,"id":"t1","output":"ready\n$ "}"#).unwrap(), "ready\n$ ");
        assert_eq!(read("terminal", r#"{"terminals":[{"title":"pwsh","startedBy":"agent","running":false}]}"#).unwrap(), "pwsh · agent (exited)");
        let tools = r#"{"tools":[{"name":"phone_touch","description":"Tap.\nMore","parameters":{}}],"not_found":["x"]}"#;
        assert_eq!(read("tool_search", tools).unwrap(), "phone_touch\n  Tap.\nNot found: x");
    }
}
