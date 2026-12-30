//! A link in a reply belongs to its chat's project. `aurora_ui` judges a file
//! link against the one project the window says is open, which is the chat's in
//! the middle; a chat of another project, open beside it, registers its own
//! folder here and its links are judged against that.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use aurora_ui::{link_target, LinkTarget, Tone};
use gpui_kit::{AnyView, App, Global, SharedString, Window};

type Open = Rc<dyn Fn(PathBuf, &mut Window, &mut App)>;

#[derive(Default)]
struct ChatLinks {
    roots: HashMap<String, PathBuf>,
    open: Option<Open>,
}

impl Global for ChatLinks {}

/// File links of `chat` are judged against `project`; one that passes is
/// handed to `open`, as `aurora_ui::on_open_file` is given the others.
pub fn set_chat_link_project(
    cx: &mut App,
    chat: &str,
    project: PathBuf,
    open: impl Fn(PathBuf, &mut Window, &mut App) + 'static,
) {
    let links = cx.default_global::<ChatLinks>();
    links.roots.insert(chat.to_string(), project);
    links.open = Some(Rc::new(open));
}

pub(crate) fn project_of(cx: &App, chat: &str) -> Option<PathBuf> {
    cx.try_global::<ChatLinks>()?.roots.get(chat).cloned()
}

/// Follow a link written in `chat`.
pub(crate) fn open(chat: &str, href: &str, window: &mut Window, cx: &mut App) {
    let Some(project) = project_of(cx, chat) else {
        return aurora_ui::open_link(href, window, cx);
    };
    match link_target(href, None, Some(&project)) {
        LinkTarget::File(path) => {
            if let Some(open) = cx.try_global::<ChatLinks>().and_then(|l| l.open.clone()) {
                open(path, window, cx);
            }
        }
        LinkTarget::Refused(reason) => aurora_ui::toast(window, cx, Tone::Neutral, reason),
        LinkTarget::Web(_) => aurora_ui::open_link(href, window, cx),
        LinkTarget::Anchor => {}
    }
}

/// The tooltip of a link in `chat`: where a click really goes.
pub(crate) fn hint(chat: &str, href: &SharedString, window: &mut Window, cx: &mut App) -> AnyView {
    let target = project_of(cx, chat).map(|root| (link_target(href, None, Some(Path::new(&root))), root));
    let words = match target {
        Some((LinkTarget::File(path), _)) => format!("File in this chat's project: {}", path.display()),
        Some((LinkTarget::Refused(reason), _)) => format!("{reason}  \u{00b7}  {href}"),
        _ => return aurora_ui::link_hint(href, window, cx),
    };
    aurora_ui::tooltip_view(words.into(), window, cx)
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use gpui_kit::{AppContext as _, Empty, IntoElement, Render, TestAppContext};

    use super::*;

    struct Blank;

    impl Render for Blank {
        fn render(&mut self, _: &mut Window, _: &mut gpui_kit::Context<Self>) -> impl IntoElement {
            Empty
        }
    }

    #[gpui_kit::test]
    fn a_chats_file_link_opens_in_its_own_project(cx: &mut TestAppContext) {
        let root = std::env::temp_dir().join(format!("aurora-chat-links-{}", std::process::id()));
        let (mine, other) = (root.join("mine"), root.join("other"));
        for folder in [&mine, &other] {
            std::fs::create_dir_all(folder).expect("folder");
        }
        std::fs::write(other.join("a.rs"), "x").expect("file");
        let opened: Rc<RefCell<Vec<PathBuf>>> = Rc::default();
        let (seen, kept, project) = (opened.clone(), opened.clone(), other.clone());
        cx.update(|cx| {
            gpui_kit::init(cx);
            aurora_ui::set_link_project(cx, Some(mine));
            aurora_ui::on_open_file(cx, move |path, _, _| kept.borrow_mut().push(path));
            set_chat_link_project(cx, "beside", project, move |path, _, _| {
                seen.borrow_mut().push(path.join("by the chat"))
            });
        });
        let (_, cx) = cx.add_window_view(|window, cx| {
            gpui_kit::component::Root::new(cx.new(|_| Blank), window, cx)
        });
        cx.update(|window, cx| {
            open("beside", "a.rs", window, cx);
            // The chat in the middle has no such file.
            open("middle", "a.rs", window, cx);
        });
        assert_eq!(*opened.borrow(), [other.join("a.rs").join("by the chat")]);
        let _ = std::fs::remove_dir_all(root);
    }
}
