//! What is typed belongs to its chat: the words, pills and pictures waiting to
//! be sent stay with the chat they were written in, and so does anything said
//! about them. Another chat shows its own.
//!
//! A chat not written yet has a new id each time it is made, so the window
//! names the place its words are kept instead (today's `new:<project>`,
//! `useAgentDraftStore.ts`). The words, not the pills or pictures, outlive the
//! program.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use aurora_theme as theme;
use gpui_kit::component::input::InputContent;
use gpui_kit::{Context, Image, Task, Window};

use crate::Composer;

const FILE: &str = "drafts.json";
/// The lines behind the terminal pills named in `FILE`.
const TERMINAL_FILE: &str = "draft-terminal.json";

pub(crate) struct Draft {
    content: InputContent,
    pictures: Vec<Arc<Image>>,
}

impl Draft {
    fn is_empty(&self) -> bool {
        self.content.text().is_empty() && self.pictures.is_empty()
    }
}

#[derive(Default)]
pub(crate) struct Drafts {
    /// Where the words in the box are kept: a chat's id, or its alias.
    shown: Option<String>,
    /// Places with something unsent, other than the shown one.
    kept: HashMap<String, Draft>,
    /// The message last sent, in case it does not get through.
    sent: Option<(Option<String>, Draft)>,
    /// Chat id → the place its words are kept, when not under its own id.
    aliases: HashMap<String, String>,
    /// Where the words are written between runs.
    file: Option<PathBuf>,
    /// The write in waiting.
    saving: Option<Task<()>>,
}

impl Drafts {
    fn key(&self, chat: &str) -> String {
        self.aliases.get(chat).cloned().unwrap_or_else(|| chat.to_string())
    }
}

/// The saved words; nothing when there is no file, and said when it cannot be
/// read.
fn load(file: &Path) -> BTreeMap<String, String> {
    let Ok(words) = std::fs::read_to_string(file) else {
        return BTreeMap::new();
    };
    serde_json::from_str(&words).unwrap_or_else(|error| {
        eprintln!("the unsent words could not be read: {error}");
        BTreeMap::new()
    })
}

fn write(file: &Path, words: &impl serde::Serialize) -> std::io::Result<()> {
    if let Some(folder) = file.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let part = file.with_extension("json.writing");
    std::fs::write(&part, serde_json::to_string(words)?)?;
    std::fs::rename(part, file)
}

/// The Enter that sent it may have left a new line at the end.
fn without_the_sending_line(content: InputContent) -> InputContent {
    let trimmed = content.text().trim_end_matches('\n');
    if trimmed.len() == content.text().len() {
        return content;
    }
    let trimmed = trimmed.to_string();
    with_pills_of(content, trimmed)
}

/// `text` with the pills of `content`, which starts the same.
fn with_pills_of(content: InputContent, text: String) -> InputContent {
    let mut kept = InputContent::new(text);
    for span in content.tokens() {
        match kept.clone().with_token(span.range(), span.token().clone()) {
            Ok(with) => kept = with,
            // A pill that no longer fits stays as its words.
            Err(_) => continue,
        }
    }
    kept
}

impl Composer {
    /// Keep unsent words in `folder` between runs, and bring back what was
    /// there.
    pub fn keep_drafts_in(&mut self, folder: Option<PathBuf>) {
        let Some(file) = folder.map(|folder| folder.join(FILE)) else {
            return;
        };
        match std::fs::read_to_string(file.with_file_name(TERMINAL_FILE)) {
            Ok(words) => match serde_json::from_str(&words) {
                Ok(kept) => self.terminal_restore(&kept),
                Err(error) => eprintln!("the unsent terminal lines could not be read: {error}"),
            },
            // None were kept.
            Err(_) => {}
        }
        for (key, words) in load(&file) {
            let content = self.with_terminal_pills(words);
            self.drafts.kept.entry(key).or_insert_with(|| Draft {
                content,
                pictures: Vec::new(),
            });
        }
        self.drafts.file = Some(file);
    }

    /// Where `chat`'s unsent words are kept: `Some` while it has no message
    /// (one place for a project's new chat), `None` once it is written, when
    /// they are its own.
    pub fn set_draft_key(&mut self, chat: &str, key: Option<String>, cx: &mut Context<Self>) {
        // On disk too the words move to their new place.
        self.save_drafts_soon(cx);
        match key {
            Some(key) => {
                self.drafts.aliases.insert(chat.to_string(), key);
            }
            None => {
                let Some(old) = self.drafts.aliases.remove(chat) else {
                    return;
                };
                let old = Some(old);
                if self.drafts.shown == old {
                    self.drafts.shown = Some(chat.to_string());
                }
                if let Some(draft) = old.as_ref().and_then(|old| self.drafts.kept.remove(old)) {
                    self.drafts.kept.insert(chat.to_string(), draft);
                }
                if let Some(sent) = &mut self.drafts.sent {
                    if sent.0 == old {
                        sent.0 = Some(chat.to_string());
                    }
                }
            }
        }
    }

    /// Write the words down once typing has paused for a moment.
    pub(crate) fn save_drafts_soon(&mut self, cx: &mut Context<Self>) {
        if self.drafts.file.is_none() {
            return;
        }
        let wait = cx.background_executor().timer(theme::motion::SLOW);
        self.drafts.saving = Some(cx.spawn(async move |this, cx| {
            wait.await;
            // Fails only once the window is gone.
            let _ = this.update(cx, |this, cx| this.save_drafts(cx));
        }));
    }

    pub(crate) fn save_drafts(&mut self, cx: &mut Context<Self>) {
        let Some(file) = self.drafts.file.clone() else {
            return;
        };
        // A write in waiting has nothing left to say.
        self.drafts.saving = None;
        let mut words: BTreeMap<String, String> = self
            .drafts
            .kept
            .iter()
            .map(|(key, draft)| (key.clone(), draft.content.text().to_string()))
            .collect();
        if let Some(shown) = &self.drafts.shown {
            words.insert(shown.clone(), self.text(cx));
        }
        words.retain(|_, words| !words.trim().is_empty());
        // What the terminal pills stand for goes first, so that the words never
        // name lines that are not there.
        let lines = self.terminal_kept(&words);
        if let Err(error) = write(&file.with_file_name(TERMINAL_FILE), &lines)
            .and_then(|()| write(&file, &words))
        {
            eprintln!("the unsent words could not be kept: {error}");
        }
    }

    fn take_box(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Draft {
        let content = self.input.read(cx).content();
        let pictures = std::mem::take(&mut self.tray.staged);
        self.fill_box("", window, cx);
        Draft { content, pictures }
    }

    fn put_box(&mut self, draft: Draft, window: &mut Window, cx: &mut Context<Self>) {
        self.fill_box(draft.content, window, cx);
        self.tray.staged = draft.pictures;
    }

    /// Show the open chat's own draft. Cheap when the chat has not changed, so
    /// every way into the box calls it first.
    pub(crate) fn follow_draft(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let next = self.queue.chat.as_deref().map(|chat| self.drafts.key(chat));
        if self.drafts.shown == next {
            return;
        }
        let was = std::mem::replace(&mut self.drafts.shown, next.clone());
        let kept = next.as_ref().and_then(|key| self.drafts.kept.remove(key));
        // Words typed before there was any chat go with the first one.
        if was.is_none() && kept.is_none() {
            return;
        }
        let old = self.take_box(window, cx);
        if let Some(was) = was.filter(|_| !old.is_empty()) {
            self.drafts.kept.insert(was, old);
        }
        if let Some(draft) = kept {
            self.put_box(draft, window, cx);
        }
        // What was said about the other chat's words is not about these.
        self.tray.quiet();
        self.annotator = None;
    }

    /// Words typed to `chat` in another box (the small window) and not sent:
    /// they go on after its own unsent words, whichever chat is on screen.
    pub fn add_unsent(&mut self, chat: &str, words: &str, window: &mut Window, cx: &mut Context<Self>) {
        if words.trim().is_empty() {
            return;
        }
        self.follow_draft(window, cx);
        let key = self.drafts.key(chat);
        let shown = self.drafts.shown.as_deref() == Some(key.as_str());
        let old = if shown { Some(self.take_box(window, cx)) } else { self.drafts.kept.remove(&key) };
        let (content, pictures) = match old {
            Some(old) if !old.content.text().trim().is_empty() => {
                let all = format!("{}\n{words}", old.content.text());
                (with_pills_of(old.content, all), old.pictures)
            }
            old => (InputContent::new(words.to_string()), old.map(|old| old.pictures).unwrap_or_default()),
        };
        let draft = Draft { content, pictures };
        if shown {
            self.put_box(draft, window, cx);
        } else {
            self.drafts.kept.insert(key, draft);
        }
        self.save_drafts_soon(cx);
        cx.notify();
    }

    /// Keep what is about to be sent until the engine has taken it.
    pub(crate) fn remember_sent(&mut self, content: InputContent, pictures: Vec<Arc<Image>>) {
        let chat = self.drafts.shown.clone();
        let content = without_the_sending_line(content);
        self.drafts.sent = Some((chat, Draft { content, pictures }));
    }

    /// The message did not get through: its words, pills and pictures go back
    /// to the chat they were sent from, whichever chat is on screen. `false`
    /// when there is nothing remembered for that chat.
    pub fn send_failed(&mut self, chat: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.follow_draft(window, cx);
        let key = self.drafts.key(chat);
        if self.drafts.sent.as_ref().and_then(|s| s.0.as_deref()) != Some(key.as_str()) {
            return false;
        }
        let Some((_, draft)) = self.drafts.sent.take() else {
            return false;
        };
        if self.drafts.shown.as_deref() == Some(key.as_str()) {
            // Something newer may have been typed: that stays.
            let now = self.take_box(window, cx);
            if now.is_empty() {
                self.put_box(draft, window, cx);
            } else {
                self.put_box(now, window, cx);
                self.drafts.sent = Some((Some(key), draft));
                return false;
            }
        } else {
            self.drafts.kept.entry(key).or_insert(draft);
        }
        true
    }

    /// The words in the box, pills written out: what would be sent.
    pub fn text(&self, cx: &gpui_kit::App) -> String {
        self.input.read(cx).value().to_string()
    }
}
