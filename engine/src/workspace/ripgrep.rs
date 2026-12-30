//! Ripgrep search: the sidecar `rg` run as JSON and folded into matches,
//! file lists or counts. Backs the agent's `grep` tool and the IDE's search
//! (`commands::ripgrep_search`).

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::process::streams::try_kill_pid;

#[cfg(target_os = "windows")]
const CREATE_NO_WINDOW: u32 = 0x08000000;
#[cfg(target_os = "windows")]
const CREATE_NEW_PROCESS_GROUP: u32 = 0x00000200;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RipgrepSearchRequest {
    pub case_insensitive: Option<bool>,
    pub context_lines: Option<u32>,
    pub glob: Option<String>,
    pub is_regex: Option<bool>,
    pub max_results: Option<u32>,
    pub output_mode: Option<String>,
    pub path: String,
    pub pattern: String,
    pub timeout_ms: Option<u64>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RipgrepMatch {
    pub after_context: Option<Vec<String>>,
    /// Line number of the first `after_context` entry, so a reader can place
    /// the context without counting.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub after_context_start_line: Option<usize>,
    pub before_context: Option<Vec<String>>,
    /// Line number of the first `before_context` entry.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub before_context_start_line: Option<usize>,
    pub content: String,
    pub file: String,
    pub line_number: usize,
}

/// Hand the context lines ripgrep printed between two matches (or before the
/// first / after the last) to the matches they belong to, BY LINE NUMBER.
///
/// ripgrep's JSON stream is `context… match context… context… match`, with
/// no marker saying which context lines trail the previous match and which
/// lead the next. The old parser pooled everything since the last match and
/// gave the whole pool to BOTH sides: with `-C1` and matches at lines 14 and
/// 24, line 23 was reported as after-context of 14 and line 15 as
/// before-context of 24 (harness run 2026-09-28, thread `5c20f9a3`). Context
/// carries no line numbers of its own in the reply, so the model could not
/// see the bleed and believed `if (!todo)` followed the first `throw`.
///
/// A line within `context_lines` after the previous match trails it; a line
/// within `context_lines` before the next match leads it. Both can be true
/// when the matches are close, and then the line belongs to both, which is
/// exactly what `rg` prints.
pub(crate) struct PendingContext {
    pub(crate) lines: Vec<(usize, String)>,
}

impl PendingContext {
    pub(crate) fn trailing(&self, previous_match_line: usize, context_lines: usize) -> Vec<(usize, String)> {
        self.lines
            .iter()
            .filter(|(line, _)| {
                *line > previous_match_line && *line <= previous_match_line + context_lines
            })
            .cloned()
            .collect()
    }

    pub(crate) fn leading(&self, next_match_line: usize, context_lines: usize) -> Vec<(usize, String)> {
        self.lines
            .iter()
            .filter(|(line, _)| {
                *line < next_match_line && *line + context_lines >= next_match_line
            })
            .cloned()
            .collect()
    }
}

pub(crate) fn append_after_context(target: &mut RipgrepMatch, lines: Vec<(usize, String)>) {
    if lines.is_empty() {
        return;
    }
    if target.after_context_start_line.is_none() {
        target.after_context_start_line = lines.first().map(|(line, _)| *line);
    }
    target
        .after_context
        .get_or_insert_with(Vec::new)
        .extend(lines.into_iter().map(|(_, text)| text));
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RipgrepFileCount {
    pub count: usize,
    pub file: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RipgrepSearchResponse {
    pub counts: Option<Vec<RipgrepFileCount>>,
    pub error: Option<String>,
    pub files: Option<Vec<String>>,
    pub matches: Option<Vec<RipgrepMatch>>,
    /// Plain-language note about the result set — what was capped, and the way
    /// out. Present on truncation and on an empty result; absent otherwise.
    pub message: Option<String>,
    pub pattern: String,
    /// How many items the response actually carries, in the unit `max_results`
    /// capped (matches for `content`, files for the other two modes).
    pub returned: Option<usize>,
    pub success: bool,
    pub tool: String,
    /// Total files with matches. Present only when the search ran to completion
    /// — a truncated search stops just past the cap and never counted them.
    pub total_files: Option<usize>,
    /// Total matches found. Present only when the search ran to completion; see
    /// `total_files`. Use `returned` for how much this response carries.
    pub total_matches: Option<usize>,
    pub truncated: Option<bool>,
}

const DEFAULT_RG_TIMEOUT_MS: u64 = 30_000;
const MAX_RG_TIMEOUT_MS: u64 = 300_000;
const MIN_RG_TIMEOUT_MS: u64 = 1_000;

fn decode_rg_text(raw: &Value) -> String {
    raw.get("text")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

/// Put a ripgrep-reported path back into the absolute form callers expect.
///
/// Searching runs with the search directory as the working directory (so that
/// slash-bearing globs anchor correctly), which makes ripgrep emit paths like
/// `.\src\main.rs`. Every consumer of this command — the transcript file chips,
/// "open in IDE", the review panel — needs a real path, so the relative form is
/// rejoined to the directory it was relative to. `None` (a single-file search)
/// leaves the path exactly as ripgrep reported it.
pub(crate) fn absolutize_rg_path(search_dir: Option<&PathBuf>, reported: String) -> String {
    let Some(dir) = search_dir else {
        return reported;
    };
    let trimmed = reported
        .strip_prefix("./")
        .or_else(|| reported.strip_prefix(".\\"))
        .unwrap_or(&reported);
    if trimmed.is_empty() {
        return dir.to_string_lossy().to_string();
    }
    dir.join(trimmed).to_string_lossy().to_string()
}

fn decode_rg_path(data: &Value) -> Option<String> {
    data.get("path").map(decode_rg_text)
}

fn trim_line_endings(value: String) -> String {
    value
        .trim_end_matches('\n')
        .trim_end_matches('\r')
        .to_string()
}

/// Split a comma-separated list of globs into individual `--glob` arguments.
///
/// The comma is BOTH our list separator and glob syntax, so this cannot be a
/// plain `split(',')`. It used to be, and it silently destroyed the single most
/// natural way to write a multi-extension filter: `**/*.{ts,tsx}` was cut into
/// `**/*.{ts` and `tsx}`, and ripgrep rejected the first fragment with
/// "unclosed alternate group; missing '}'". The model had written a correct
/// glob and the harness broke it before ripgrep ever saw it — so the error read
/// as the model's fault and no rephrasing could fix it.
///
/// Commas are therefore separators only at the top level: inside `{…}`
/// alternation, inside a `[…]` character class, or after a backslash escape,
/// they belong to the pattern.
///
/// Unbalanced input is passed through rather than repaired. A stray `{` means
/// the caller's glob is genuinely malformed, and ripgrep's own message names
/// the problem far better than a guess at what was meant.
pub(crate) fn parse_glob_patterns(glob: &Option<String>) -> Vec<String> {
    let Some(value) = glob.as_ref() else {
        return Vec::new();
    };

    let mut patterns: Vec<String> = Vec::new();
    let mut current = String::new();
    let mut brace_depth: usize = 0;
    let mut in_class = false;
    let mut escaped = false;

    // Takes both buffers as arguments rather than capturing them, so it needs no
    // `mut` of its own and never fights the borrow checker mid-loop.
    let flush = |current: &mut String, patterns: &mut Vec<String>| {
        let trimmed = current.trim();
        if !trimmed.is_empty() {
            patterns.push(trimmed.to_string());
        }
        current.clear();
    };

    for character in value.chars() {
        if escaped {
            current.push(character);
            escaped = false;
            continue;
        }
        match character {
            '\\' => {
                current.push(character);
                escaped = true;
            }
            '[' if !in_class => {
                in_class = true;
                current.push(character);
            }
            ']' if in_class => {
                in_class = false;
                current.push(character);
            }
            '{' if !in_class => {
                brace_depth += 1;
                current.push(character);
            }
            '}' if !in_class => {
                brace_depth = brace_depth.saturating_sub(1);
                current.push(character);
            }
            ',' if brace_depth == 0 && !in_class => {
                flush(&mut current, &mut patterns);
            }
            _ => current.push(character),
        }
    }
    flush(&mut current, &mut patterns);

    patterns
}

/// The line a capped search ends with: what was returned out of what exists,
/// each number in its own unit, and the way out.
///
/// `totals` is `(files, matches)` for the whole search, or `None` when the
/// clock stopped it before the totals were known. A content search is capped
/// in matches, so its total is the match count; it used to print the FILE
/// count there ("the first 1 matches of 1 (31 matches in all)", an agent's
/// report on 2026-11-08). The other modes are capped in files.
fn truncation_message(output_mode: &str, returned: usize, totals: Option<(usize, usize)>) -> String {
    let plural = |count: usize, one: &'static str, many: &'static str| {
        if count == 1 { one } else { many }
    };
    let shown = match (output_mode, totals) {
        ("files_with_matches" | "count", Some((files, matches))) => format!(
            "Showing the first {returned} of {files} {} ({matches} {} in all)",
            plural(files, "file", "files"),
            plural(matches, "match", "matches"),
        ),
        ("files_with_matches" | "count", None) => format!(
            "Showing the first {returned} {}; more exist",
            plural(returned, "file", "files")
        ),
        (_, Some((files, matches))) => format!(
            "Showing the first {returned} of {matches} {} in {files} {}",
            plural(matches, "match", "matches"),
            plural(files, "file", "files"),
        ),
        (_, None) => format!(
            "Showing the first {returned} {}; more exist",
            plural(returned, "match", "matches")
        ),
    };
    format!(
        "{shown}. Raise `max_results`, narrow `pattern`, or scope the search with `path` / \
         `glob`. Files are in path order."
    )
}

/// Every logical core. ripgrep's own default stops at 12 threads; a search is
/// short and the user is waiting on it, so it gets the whole machine.
fn search_threads() -> usize {
    std::thread::available_parallelism()
        .map(std::num::NonZeroUsize::get)
        .unwrap_or(4)
        .max(1)
}

/// The first `cap + 1` match rows in path order, kept while ripgrep's worker
/// threads report files in whatever order they finish them.
///
/// Storing every row would make a broad search hold thousands of rows only to
/// throw them away; storing the first rows to ARRIVE made two identical capped
/// searches return different files (dogfood F17). So rows are kept per file in
/// a path-ordered map, and the file at the end of that map is dropped as soon
/// as the files before it already hold more than `cap` rows: nothing in it can
/// be among the first `cap + 1` any more. Its path becomes the `boundary`; any
/// file at or past it is only counted from then on. The boundary only moves
/// down, because a file arriving later is either before it (kept, and may push
/// the boundary down further) or past it (ignored).
///
/// Memory stays near `cap` rows plus the rows of the one file at the edge.
pub(crate) struct KeptMatches {
    cap: usize,
    files: std::collections::BTreeMap<PathBuf, Vec<RipgrepMatch>>,
    stored: usize,
    boundary: Option<PathBuf>,
}

impl KeptMatches {
    pub(crate) fn new(cap: usize) -> Self {
        Self {
            cap,
            files: std::collections::BTreeMap::new(),
            stored: 0,
            boundary: None,
        }
    }

    /// Can a row from `file` still be among the first `cap + 1`?
    pub(crate) fn accepts(&self, file: &Path) -> bool {
        self.boundary.as_deref().map_or(true, |boundary| file < boundary)
    }

    /// The latest row kept for `file`, for trailing context.
    pub(crate) fn last_mut(&mut self, file: &Path) -> Option<&mut RipgrepMatch> {
        self.files.get_mut(file)?.last_mut()
    }

    /// Keep `row` (the caller checked [`Self::accepts`]) and return the files
    /// that can no longer place, so their pending context can go too.
    pub(crate) fn push(&mut self, file: PathBuf, row: RipgrepMatch) -> Vec<PathBuf> {
        self.files.entry(file).or_default().push(row);
        self.stored += 1;
        let mut dropped = Vec::new();
        while self.files.len() > 1 {
            let Some((last, rows)) = self.files.last_key_value() else {
                break;
            };
            if self.stored - rows.len() <= self.cap {
                break;
            }
            let last = last.clone();
            if let Some(rows) = self.files.remove(&last) {
                self.stored -= rows.len();
            }
            self.boundary = Some(last.clone());
            dropped.push(last);
        }
        dropped
    }

    /// The kept rows in path order (line order within a file), at most `limit`.
    pub(crate) fn into_matches(self, limit: usize) -> Vec<RipgrepMatch> {
        self.files.into_values().flatten().take(limit).collect()
    }
}

pub async fn ripgrep_search(
    request: RipgrepSearchRequest,
) -> Result<RipgrepSearchResponse, String> {
    use std::collections::{BTreeMap, HashMap, HashSet};
    use std::process::Stdio;

    let RipgrepSearchRequest {
        case_insensitive,
        context_lines,
        glob,
        is_regex,
        max_results,
        output_mode,
        path,
        pattern,
        timeout_ms,
    } = request;

    let resolved_output_mode = output_mode.unwrap_or_else(|| "content".to_string());
    let resolved_context_lines = context_lines.unwrap_or(0);
    let resolved_max_results = max_results.unwrap_or(50).max(1) as usize;
    let resolved_timeout_ms = timeout_ms
        .unwrap_or(DEFAULT_RG_TIMEOUT_MS)
        .clamp(MIN_RG_TIMEOUT_MS, MAX_RG_TIMEOUT_MS);
    let timeout = std::time::Duration::from_millis(resolved_timeout_ms);

    // Aurora's own ripgrep, falling back to the user's. Resolving to a
    // concrete path (rather than spawning the bare name "rg") is what makes
    // search work on a machine that has never had ripgrep installed — the
    // case that used to return a bare `program not found` and take the
    // agent's content search with it.
    let Some(rg) = crate::sidecar::ripgrep() else {
        return Ok(RipgrepSearchResponse {
            counts: None,
            error: Some(crate::sidecar::ripgrep_missing_message()),
            files: None,
            matches: None,
            message: None,
            pattern,
            returned: None,
            success: false,
            tool: "grep".to_string(),
            total_files: None,
            total_matches: None,
            truncated: None,
        });
    };

    let mut cmd = crate::sidecar::ripgrep_command(rg);
    cmd.arg("--json")
        .arg("--line-number")
        .arg("--with-filename")
        .arg("--hidden")
        // Every core. A capped result must still be the same "first N" on
        // every run (dogfood F17), but that order is now made here, by
        // `KeptMatches` and the path-ordered maps below, not by `--sort path`:
        // that flag forces ripgrep onto one thread, and on a 8,000-file
        // monorepo one search took 21 s single-threaded against 0.2 s on all
        // cores with `.git` skipped (2026-11-02, QuantumHUB).
        .arg("--threads")
        .arg(search_threads().to_string())
        // `--hidden` keeps `.github`, `.env.example`, `.aurora` searchable, but
        // it also walked git's own storage: 3,084 of those 8,000 files and
        // 159 MB, with matches in `.git/logs/HEAD` and `COMMIT_EDITMSG` coming
        // back as results. First, so a caller's own glob can still win, and a
        // search whose `path` is inside `.git` still works (no `.git`
        // component below the search root).
        .arg("--glob")
        .arg("!.git");
    // NB: deliberately NO `--max-count`. That is ripgrep's PER-FILE limit, and
    // passing `max_results` to it meant a "200 result" search could collect 200
    // matches *from every file* — thousands of rows — while `files_with_matches`
    // and `count` were never bounded at all. The cap is enforced below, on the
    // unit the caller actually asked to limit, by stopping the read early.

    if !is_regex.unwrap_or(true) {
        cmd.arg("--fixed-strings");
    }

    if case_insensitive.unwrap_or(false) {
        cmd.arg("--ignore-case");
    }

    if resolved_context_lines > 0 {
        cmd.arg("--context").arg(resolved_context_lines.to_string());
    }

    // A glob that matches every folder would open ignored ones and `.git`
    // (`glob_rules`): then only what is to be left out goes to ripgrep, and the
    // files it reports are held against the globs here.
    let globs = parse_glob_patterns(&glob);
    let shape = if globs.iter().any(|glob| super::glob_rules::matches_everything(glob))
        && Path::new(&path).is_dir()
    {
        Some(super::glob_rules::Shape::new(Path::new(&path), globs.iter().map(String::as_str))?)
    } else {
        None
    };
    for pattern in &globs {
        if shape.is_none() || pattern.starts_with('!') {
            cmd.arg("--glob").arg(pattern);
        }
    }

    // Run IN the search directory with `.` as the operand, rather than passing
    // the directory as the operand.
    //
    // ripgrep anchors a slash-bearing glob (`apps/x/src/**/*.ts`) to the WORKING
    // DIRECTORY, not to the path operand. Passing an absolute root therefore made
    // every path-qualified glob match nothing at all, while bare patterns like
    // `**/*.rs` kept working — a silent empty result set from a tool that looks
    // perfectly functional. `glob.rs` already ran in the root for exactly this
    // reason; `grep` never got the same treatment.
    //
    // A `path` naming a single FILE keeps the operand form: there is no directory
    // to run in, and a glob filter over one explicit file is meaningless anyway.
    let search_dir = Path::new(&path).is_dir().then(|| PathBuf::from(&path));
    if let Some(dir) = &search_dir {
        cmd.current_dir(dir);
    }
    // The pattern rides behind `-e`, never as a bare positional: a pattern that
    // itself starts with `-` (CSS custom properties like `--color-border-…`,
    // CLI flags in docs) is otherwise parsed by ripgrep as flags and the whole
    // call dies with "unrecognized flag". `-e` composes with `--fixed-strings`.
    cmd.arg("-e")
        .arg(&pattern)
        .arg(match &search_dir {
            Some(_) => ".",
            None => path.as_str(),
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    #[cfg(target_os = "windows")]
    cmd.creation_flags(CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP);

    let child = cmd.spawn().map_err(|error| {
        format!(
            "Failed to execute ripgrep at {} ({}): {}",
            rg.path.display(),
            rg.source.as_str(),
            error
        )
    })?;
    let mut child = child;
    let pid = child.id();

    let Some(stdout_pipe) = child.stdout.take() else {
        return Err("ripgrep produced no stdout pipe".to_string());
    };
    // Drain stderr on its own task. Reading stdout to completion while stderr
    // fills its pipe buffer would deadlock; `wait_with_output` used to handle
    // that, and streaming stdout means we now own it.
    let stderr_pipe = child.stderr.take();
    let stderr_task = tokio::spawn(async move {
        use tokio::io::AsyncReadExt;
        let mut collected = Vec::new();
        if let Some(mut pipe) = stderr_pipe {
            let _ = pipe.read_to_end(&mut collected).await;
        }
        String::from_utf8_lossy(&collected).trim().to_string()
    });

    // Every file with a match and its count, in path order whatever order the
    // worker threads finished them in. File names and numbers only, so this
    // stays small even when the matches themselves are not kept.
    let mut counts_by_file: BTreeMap<PathBuf, usize> = BTreeMap::new();
    // Files ripgrep has finished with — the only point at which that file's
    // match count is final, since it streams every match before the `end` event.
    let mut ended_files: HashSet<PathBuf> = HashSet::new();
    let mut total_counted: usize = 0;
    let mut kept = KeptMatches::new(resolved_max_results);
    let mut pending_context_by_file: HashMap<PathBuf, PendingContext> = HashMap::new();
    let context_window = resolved_context_lines as usize;
    let mut truncated = false;
    // Every mode reads to the end so a capped answer still knows its totals
    // (dogfood F18, F37). Only the match rows that can still be among the first
    // `max_results` in path order are stored (`KeptMatches`); the rest are
    // counted. A timeout after the cap filled still returns the list.
    let content_mode = resolved_output_mode != "files_with_matches" && resolved_output_mode != "count";

    // Have we now seen MORE than the caller asked for? Measured on the unit the
    // active output mode actually returns, so `max_results` means the same
    // thing whichever mode is in play. Seeing one unit past the cap is what
    // makes `truncated` an observation rather than a guess: stopping exactly at
    // the cap could never distinguish "exactly N results" from "N and counting".
    let over_cap = |total: usize, files: usize, ended: usize| -> bool {
        match resolved_output_mode.as_str() {
            "files_with_matches" => files > resolved_max_results,
            "count" => ended > resolved_max_results,
            _ => total > resolved_max_results,
        }
    };

    let scan = async {
        use tokio::io::AsyncBufReadExt;
        let mut lines = tokio::io::BufReader::new(stdout_pipe).lines();

        while let Some(line) = lines
            .next_line()
            .await
            .map_err(|error| format!("Failed to read rg output: {error}"))?
        {
            let line = line.as_str();
            if line.trim().is_empty() {
                continue;
            }

            let event: Value = serde_json::from_str(line)
                .map_err(|error| format!("Failed to parse rg output: {}", error))?;

            let event_type = event
                .get("type")
                .and_then(Value::as_str)
                .unwrap_or_default();

            if let Some(shape) = &shape {
                let file = event.get("data").and_then(decode_rg_path);
                if file.is_some_and(|file| !shape.takes(&file)) {
                    continue;
                }
            }

            if event_type == "end" {
                if let Some(file_path) = event.get("data").and_then(decode_rg_path) {
                    ended_files.insert(PathBuf::from(absolutize_rg_path(
                        search_dir.as_ref(),
                        file_path,
                    )));
                }
            }

            if event_type == "match" {
                let Some(data) = event.get("data") else {
                    continue;
                };

                let Some(file_path) = decode_rg_path(data) else {
                    continue;
                };
                let file_path = PathBuf::from(absolutize_rg_path(search_dir.as_ref(), file_path));

                *counts_by_file.entry(file_path.clone()).or_insert(0) += 1;
                total_counted += 1;

                if content_mode && kept.accepts(&file_path) {
                    let line_number =
                        data.get("line_number").and_then(Value::as_u64).unwrap_or(0) as usize;

                    let content = trim_line_endings(decode_rg_text(
                        data.get("lines").unwrap_or(&Value::Null),
                    ));
                    let pending_context = pending_context_by_file
                        .remove(&file_path)
                        .unwrap_or(PendingContext { lines: Vec::new() });

                    if let Some(previous_match) = kept.last_mut(&file_path) {
                        let trailing =
                            pending_context.trailing(previous_match.line_number, context_window);
                        append_after_context(previous_match, trailing);
                    }
                    let leading = pending_context.leading(line_number, context_window);

                    let row = RipgrepMatch {
                        after_context: None,
                        after_context_start_line: None,
                        before_context_start_line: leading.first().map(|(line, _)| *line),
                        before_context: if leading.is_empty() {
                            None
                        } else {
                            Some(leading.into_iter().map(|(_, text)| text).collect())
                        },
                        content,
                        file: file_path.to_string_lossy().to_string(),
                        line_number,
                    };
                    for dropped in kept.push(file_path, row) {
                        pending_context_by_file.remove(&dropped);
                    }
                }
            }

            if event_type == "context" && content_mode {
                let Some(data) = event.get("data") else {
                    continue;
                };

                let Some(file_path) = decode_rg_path(data) else {
                    continue;
                };
                let file_path = PathBuf::from(absolutize_rg_path(search_dir.as_ref(), file_path));
                if !kept.accepts(&file_path) {
                    continue;
                }

                let context_line =
                    data.get("line_number").and_then(Value::as_u64).unwrap_or(0) as usize;
                let context_content =
                    trim_line_endings(decode_rg_text(data.get("lines").unwrap_or(&Value::Null)));

                pending_context_by_file
                    .entry(file_path)
                    .or_insert_with(|| PendingContext { lines: Vec::new() })
                    .lines
                    .push((context_line, context_content));
            }

            if over_cap(total_counted, counts_by_file.len(), ended_files.len()) {
                truncated = true;
            }
        }
        Ok::<(), String>(())
    };

    let timed_out = match tokio::time::timeout(timeout, scan).await {
        Ok(result) => {
            result?;
            false
        }
        Err(_) => true,
    };

    // Preserve the real exit status on EOF. Killing here used to race a normal
    // exit and turn useful search failures into an unexplained killed process.
    if timed_out {
        let _ = child.start_kill();
        if let Some(pid) = pid {
            let _ = try_kill_pid(pid);
        }
    }
    let status = child.wait().await.ok();
    let stderr = stderr_task.await.unwrap_or_default();

    // A list that already filled its cap before the clock ran out is still a
    // valid capped answer; only its grand totals are unknown.
    let capped_before_timeout = timed_out && truncated;
    if timed_out && !capped_before_timeout {
        return Ok(RipgrepSearchResponse {
            counts: None,
            error: Some(format!(
                "ripgrep search timed out after {}ms — hidden files are included and build output may be in scope. Set `path` to your source folder or exclude generated/dependency folders with `glob` (for example, `!**/node_modules/**`)",
                timeout.as_millis()
            )),
            files: None,
            matches: None,
            message: None,
            pattern,
            returned: None,
            success: false,
            tool: "grep".to_string(),
            total_files: None,
            total_matches: None,
            truncated: None,
        });
    }

    // A clock that stopped ripgrep mid-file leaves that file half counted. A
    // count list only ever names finished files.
    if resolved_output_mode == "count" && timed_out {
        counts_by_file.retain(|file, _| ended_files.contains(file));
    }

    // Before the trim: these cover the whole search (unless the clock stopped it).
    let scanned_total_matches = counts_by_file.values().sum::<usize>();
    let scanned_total_files = counts_by_file.len();

    for (file_path, pending) in pending_context_by_file {
        if let Some(last_match) = kept.last_mut(&file_path) {
            let trailing = pending.trailing(last_match.line_number, context_window);
            append_after_context(last_match, trailing);
        }
    }

    // Trim the one extra unit that proved there was more to find. Everything
    // below is already in path order.
    let limit = if truncated { resolved_max_results } else { usize::MAX };
    let matches = kept.into_matches(limit);
    let files_with_matches: Vec<String> = counts_by_file
        .keys()
        .take(limit)
        .map(|file| file.to_string_lossy().to_string())
        .collect();
    let total_matches = scanned_total_matches;

    // A killed process has no meaningful exit code, so only trust the status
    // when we let ripgrep run to completion.
    let exit_code = if capped_before_timeout {
        Some(0)
    } else {
        status.and_then(|status| status.code())
    };

    if exit_code != Some(0) && total_matches == 0 {
        if exit_code == Some(1) {
            return Ok(RipgrepSearchResponse {
                counts: if resolved_output_mode == "count" {
                    Some(Vec::new())
                } else {
                    None
                },
                error: None,
                files: if resolved_output_mode == "files_with_matches" {
                    Some(Vec::new())
                } else {
                    None
                },
                matches: if resolved_output_mode == "content" {
                    Some(Vec::new())
                } else {
                    None
                },
                message: Some(
                    "No matches. Check the pattern, and widen `glob` / `path` if the files you \
                     expected were filtered out."
                        .to_string(),
                ),
                pattern,
                returned: Some(0),
                success: true,
                tool: "grep".to_string(),
                total_files: Some(0),
                total_matches: Some(0),
                truncated: Some(false),
            });
        }

        let error_message = if stderr.is_empty() {
            format!("ripgrep search failed (exit code {exit_code:?}, path: {path})")
        } else {
            stderr
        };

        return Ok(RipgrepSearchResponse {
            counts: None,
            error: Some(error_message),
            files: None,
            matches: None,
            message: None,
            pattern,
            returned: None,
            success: false,
            tool: "grep".to_string(),
            total_files: None,
            total_matches: None,
            truncated: None,
        });
    }

    let total_files = counts_by_file.len();

    let counts = if resolved_output_mode == "count" {
        Some(
            counts_by_file
                .iter()
                .take(limit)
                .map(|(file, count)| RipgrepFileCount {
                    file: file.to_string_lossy().to_string(),
                    count: *count,
                })
                .collect::<Vec<_>>(),
        )
    } else {
        None
    };

    let files = if resolved_output_mode == "files_with_matches" {
        Some(files_with_matches)
    } else {
        None
    };

    let content_matches = if resolved_output_mode == "content" {
        Some(matches)
    } else {
        None
    };

    // What the caller is actually holding, in the unit they capped.
    let returned = match resolved_output_mode.as_str() {
        "files_with_matches" => files.as_ref().map(Vec::len).unwrap_or(0),
        "count" => counts.as_ref().map(Vec::len).unwrap_or(0),
        _ => content_matches.as_ref().map(Vec::len).unwrap_or(0),
    };

    // Every mode reads past the cap, so the totals cover the whole search
    // unless the clock stopped it.
    let scanned_whole = !timed_out;

    // Truncation has to name itself AND the way out, or the next call is a
    // guess. A content search was stopped early, so it claims no total.
    let message = truncated.then(|| {
        truncation_message(
            &resolved_output_mode,
            returned,
            scanned_whole.then_some((scanned_total_files, scanned_total_matches)),
        )
    });

    let partial_error = if !stderr.trim().is_empty() {
        Some(format!(
            "Search returned partial results because ripgrep reported: {}",
            stderr.trim()
        ))
    } else if exit_code != Some(0) {
        Some(format!("Search returned partial results (ripgrep exit code {exit_code:?}, path: {path})"))
    } else {
        None
    };
    let complete = !truncated && partial_error.is_none();
    Ok(RipgrepSearchResponse {
        counts,
        error: partial_error.clone(),
        files,
        matches: content_matches,
        message,
        pattern,
        returned: Some(returned),
        success: partial_error.is_none(),
        tool: "grep".to_string(),
        // Totals are reported ONLY for a search that ran to completion.
        //
        // A truncated search stops one unit past the cap, so it has no idea what
        // the real total is — it would say "7" where 240 exist. Reporting that
        // as a total is the same failure as the old `min(total, cap)` clamp:
        // a number that looks measured and isn't. `returned` says exactly how
        // much is in hand and `truncated` says there is more; anything wanting a
        // true count must raise `max_results` or narrow the search. Count and
        // file modes are the exception: they read the whole search.
        total_files: if complete {
            Some(total_files)
        } else {
            (scanned_whole && partial_error.is_none()).then_some(scanned_total_files)
        },
        total_matches: if complete {
            Some(total_matches)
        } else {
            (scanned_whole && partial_error.is_none()).then_some(scanned_total_matches)
        },
        truncated: Some(truncated),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each number is named in its own unit: a content search counts matches,
    /// the other modes count files. The 2026-11-08 report was a content search
    /// printing the file count as the match total.
    #[test]
    fn a_capped_search_names_matches_and_files_separately() {
        let content = truncation_message("content", 1, Some((1, 31)));
        assert!(
            content.starts_with("Showing the first 1 of 31 matches in 1 file."),
            "{content}"
        );
        let content = truncation_message("content", 35, Some((10, 85)));
        assert!(
            content.starts_with("Showing the first 35 of 85 matches in 10 files."),
            "{content}"
        );
        let files = truncation_message("files_with_matches", 20, Some((64, 310)));
        assert!(
            files.starts_with("Showing the first 20 of 64 files (310 matches in all)."),
            "{files}"
        );
        let counts = truncation_message("count", 20, Some((64, 310)));
        assert!(counts.starts_with("Showing the first 20 of 64 files"), "{counts}");
    }

    #[test]
    fn a_search_the_clock_stopped_claims_no_total() {
        let content = truncation_message("content", 50, None);
        assert!(content.starts_with("Showing the first 50 matches; more exist."), "{content}");
        let files = truncation_message("files_with_matches", 1, None);
        assert!(files.starts_with("Showing the first 1 file; more exist."), "{files}");
        assert!(content.contains("Raise `max_results`"), "{content}");
    }

    fn row(file: &str, line: usize) -> RipgrepMatch {
        RipgrepMatch {
            after_context: None,
            after_context_start_line: None,
            before_context: None,
            before_context_start_line: None,
            content: String::new(),
            file: file.to_string(),
            line_number: line,
        }
    }

    fn feed(order: &[&str], rows_per_file: usize, cap: usize) -> Vec<(String, usize)> {
        let mut kept = KeptMatches::new(cap);
        for file in order {
            for line in 1..=rows_per_file {
                let path = PathBuf::from(file);
                if kept.accepts(&path) {
                    kept.push(path, row(file, line));
                }
            }
        }
        kept.into_matches(cap)
            .into_iter()
            .map(|r| (r.file, r.line_number))
            .collect()
    }

    /// The answer depends only on WHICH files matched, never on the order the
    /// worker threads finished them (dogfood F17 without `--sort path`).
    #[test]
    fn the_first_rows_by_path_win_whatever_order_files_arrive() {
        let in_order = feed(&["a", "b", "c", "d", "e"], 2, 3);
        assert_eq!(in_order, vec![("a".into(), 1), ("a".into(), 2), ("b".into(), 1)]);
        for order in [
            ["e", "d", "c", "b", "a"],
            ["c", "e", "a", "d", "b"],
            ["d", "b", "e", "a", "c"],
        ] {
            assert_eq!(feed(&order, 2, 3), in_order, "{order:?}");
        }
    }

    /// Files that can no longer place are let go, so a broad search does not
    /// hold every row it ever saw.
    #[test]
    fn rows_that_cannot_place_are_not_kept() {
        let mut kept = KeptMatches::new(2);
        for file in ["z", "y", "x", "b", "a"] {
            for line in 1..=3 {
                let path = PathBuf::from(file);
                if kept.accepts(&path) {
                    kept.push(path, row(file, line));
                }
            }
        }
        assert!(kept.stored <= 2 + 1 + 3, "kept {} rows", kept.stored);
        assert!(!kept.accepts(Path::new("c")), "past the boundary");
        assert!(kept.accepts(Path::new("0")), "a file before every kept one still places");
        assert_eq!(
            kept.into_matches(2).into_iter().map(|r| r.file).collect::<Vec<_>>(),
            vec!["a".to_string(), "a".to_string()],
        );
    }

    #[test]
    fn searches_use_every_core() {
        let cores = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1);
        assert_eq!(search_threads(), cores.max(1));
    }
}
