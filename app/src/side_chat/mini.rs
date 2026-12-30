//! Mini (`aurora_mini`): a chat in the small window that stays on top, while
//! the big one is put away. It is a side chat whose transcript and prompts are
//! drawn by that window, so sending, stopping, answering and waking are the
//! same as beside the open chat. One at a time.

use std::cell::RefCell;
use std::rc::Rc;

use aurora_chat_surface::Surface;
use aurora_mini::{Mini, MiniEvent, Now};
use chrono::Utc;
use gpui_kit::*;

use crate::{app_log, live, look, shell::Shell};

use super::{Read, SideChat, SideChats};

/// The open small window and the chat in it.
pub(super) struct Open {
    pub chat: Entity<SideChat>,
    pub mini: Entity<Mini>,
    pub window: AnyWindowHandle,
    _subscriptions: Vec<Subscription>,
}

impl SideChats {
    /// The chat in the small window.
    pub(super) fn small(&self) -> Option<Entity<SideChat>> {
        self.mini.borrow().as_ref().map(|open| open.chat.clone())
    }

    /// The chat in the small window, when it is this one.
    pub fn in_mini(&self, chat: &str, cx: &App) -> Option<Entity<SideChat>> {
        self.small().filter(|small| small.read(cx).id == chat)
    }

    /// The person is in the small window now.
    pub fn mini_in_front(&self, cx: &App) -> bool {
        self.mini.borrow().as_ref().is_some_and(|open| open.mini.read(cx).is_in_front())
    }

    /// Something typed there has not been sent.
    pub fn mini_is_writing(&self, chat: &str, cx: &App) -> bool {
        let mini = self.mini.borrow();
        mini.as_ref().is_some_and(|open| open.chat.read(cx).id == chat && open.mini.read(cx).is_writing(cx))
    }
}

impl SideChat {
    /// How the chat stands, for the small window.
    fn for_mini(&self, cx: &App) -> Now {
        let shell = self.shell.read(cx);
        let activity = shell.activities.get(&self.id);
        let said = activity.and_then(|activity| activity.doing.clone());
        // The running card's own words, except while a model call is being
        // tried again (as `Shell::live_line`).
        let retrying = said.as_deref().is_some_and(|said| said.starts_with("Retrying"));
        let doing = match self.read {
            Read::Loading => Some("Loading\u{2026}".to_string()),
            _ if retrying => said,
            _ => self.transcript.read(cx).now_doing().or(said),
        };
        let clock = activity.filter(|activity| activity.started_ms > 0).and_then(|activity| {
            let since = Utc::now().timestamp_millis() - activity.started_ms;
            (since >= 1000).then(|| live::elapsed(since).into())
        });
        Now {
            title: shell.rail.find(&self.id).map(|(_, chat)| chat.title.clone()).unwrap_or_default().into(),
            working: self.running || self.sending || self.read == Read::Loading,
            doing: doing.map(SharedString::from),
            clock,
            ready: self.ready(cx),
            problem: self.error.clone().or_else(|| self.why_not_send(cx).map(SharedString::from)),
        }
    }
}

impl Shell {
    /// Whether the open chat can go into the small window.
    pub fn offers_mini(&self) -> bool {
        self.engine.link().is_some() && self.selected.is_some() && !self.at_home()
    }

    /// Put the open chat into the small window and this one away.
    pub fn open_mini(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        crate::crash_trace::note("open the small window");
        let Some(id) = self.selected.clone().filter(|_| self.offers_mini()) else { return };
        if self.side_chats.in_mini(&id, cx).is_some() {
            put_away(window);
            return;
        }
        let shell = cx.entity();
        // The chat is made out there and reads this shell.
        window.defer(cx, move |window, cx| {
            // One at a time: another chat's goes, with its words.
            if let Some((other, words)) = close(&shell, cx) {
                shell.update(cx, |shell, cx| shell.keep_words(&other, &words, window, cx));
            }
            let Some(parts) = shell.read(cx).side_parts(&id) else { return };
            let made: Rc<RefCell<Option<Entity<SideChat>>>> = Rc::default();
            let keep = made.clone();
            let its = shell.clone();
            let opened = aurora_mini::open(look::folder(), Some(window), cx, move |window, cx| {
                let chat = cx.new(|cx| SideChat::new(its, id, parts, true, window, cx));
                *keep.borrow_mut() = Some(chat.clone());
                let side = chat.read(cx);
                (side.transcript.clone(), side.prompts.clone(), side.for_mini(cx))
            });
            let big = window.window_handle();
            cx.spawn(async move |cx| {
                let opened = opened.await;
                let chat = made.borrow_mut().take();
                let (window, mini, chat) = match (opened, chat) {
                    (Ok((window, mini)), Some(chat)) => (window, mini, chat),
                    (Err(error), _) => {
                        let said = format!("The Mini window did not open. {error:#}");
                        shell.update(cx, |shell, cx| shell.fail(said, cx));
                        return;
                    }
                    (Ok(_), None) => return,
                };
                cx.update(|cx| {
                    let subscriptions = follow(&shell, &chat, &mini, window, cx);
                    let side_chats = shell.read(cx).side_chats.clone();
                    *side_chats.mini.borrow_mut() =
                        Some(Open { chat, mini, window, _subscriptions: subscriptions });
                });
                // Away once the small one is there.
                if let Err(error) = big.update(cx, |_, window, _| put_away(window)) {
                    app_log::warn(&format!("the window was not put away: {error}"));
                }
            })
            .detach();
        });
    }

    /// The small window's chat in the big window again, with what was typed.
    fn back_from_mini(&mut self, chat: &str, words: String, window: &mut Window, cx: &mut Context<Self>) {
        self.keep_words(chat, &words, window, cx);
        if self.selected.as_deref() == Some(chat) {
            self.show_page(crate::pages::Page::Home, cx);
            return;
        }
        let side = if self.rail.is_aurora(chat) { Surface::Chat } else { Surface::Build };
        self.switch_surface(side, cx);
        self.open_chat(chat, cx);
    }

    /// Words typed in the small window and not sent stay with their chat.
    fn keep_words(&mut self, chat: &str, words: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.composer.update(cx, |composer, cx| composer.add_unsent(chat, words, window, cx));
    }
}

/// The big window goes to the taskbar. A test's window cannot.
fn put_away(window: &Window) {
    if !cfg!(test) {
        window.minimize_window();
    }
}

/// Close the small window, if there is one, and give back what was typed in it.
fn close(shell: &Entity<Shell>, cx: &mut App) -> Option<(String, String)> {
    let side_chats = shell.read(cx).side_chats.clone();
    let open = side_chats.mini.borrow_mut().take()?;
    let left = (open.chat.read(cx).id.clone(), open.mini.read(cx).unsent(cx));
    if let Err(error) = open.window.update(cx, |_, window, _| window.remove_window()) {
        app_log::warn(&format!("the small window was gone already: {error}"));
    }
    Some(left)
}

fn follow(
    shell: &Entity<Shell>,
    chat: &Entity<SideChat>,
    mini: &Entity<Mini>,
    window: AnyWindowHandle,
    cx: &mut App,
) -> Vec<Subscription> {
    let tell = {
        let (shell, chat, mini) = (shell.clone(), chat.clone(), mini.clone());
        move |cx: &mut App| {
            if chat.read(cx).read == Read::Gone {
                // Deleted: there is nothing to show.
                close(&shell, cx);
                return;
            }
            let now = chat.read(cx).for_mini(cx);
            mini.update(cx, |mini, cx| mini.set_now(now, cx));
            if let Some(words) = chat.update(cx, |chat, _| chat.unsent.take()) {
                let mini = mini.clone();
                let done = window.update(cx, |_, window, cx| {
                    mini.update(cx, |mini, cx| mini.give_back(&words, window, cx));
                });
                if let Err(error) = done {
                    app_log::warn(&format!("the unsent words were not put back: {error}"));
                }
            }
        }
    };
    tell(cx);
    let again = tell.clone();
    let (its, side) = (shell.clone(), chat.clone());
    vec![
        // The clock moves with the shell's.
        cx.observe(shell, move |_, cx| tell(cx)),
        cx.observe(chat, move |_, cx| again(cx)),
        cx.subscribe(mini, move |_, event, cx| match event {
            MiniEvent::Send(text) => {
                let text = text.clone();
                side.update(cx, |chat, cx| chat.send(text, cx));
            }
            MiniEvent::Read => {
                let id = side.read(cx).id.clone();
                its.update(cx, |shell, cx| {
                    if shell.unseen.remove(&id) {
                        cx.notify();
                    }
                });
            }
            MiniEvent::Expand | MiniEvent::Close => {
                let expand = *event == MiniEvent::Expand;
                let Some((id, words)) = close(&its, cx) else { return };
                let (shell, big) = (its.clone(), its.read(cx).window);
                let done = big.update(cx, |_, window, cx| {
                    if expand {
                        window.activate_window();
                    }
                    shell.update(cx, |shell, cx| {
                        if expand {
                            shell.back_from_mini(&id, words, window, cx);
                        } else {
                            shell.keep_words(&id, &words, window, cx);
                        }
                    });
                });
                if let Err(error) = done {
                    app_log::warn(&format!("the big window was not reached: {error}"));
                }
            }
        }),
    ]
}
