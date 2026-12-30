//! What the person has open in the side panel, sent with each message as today
//! sends it (`useAgentWindowSend.ts`): the file tabs' paths in their order, and
//! the one in front. The engine writes them as `<open_files>`.

use aurora_engine_link::EngineLink;
use aurora_panels::{Kind, Tab};
use gpui_kit::Context;

use crate::shell::Shell;

/// The file tabs among `tabs`, and the path of the one that is `front`.
pub(crate) fn files<'a, Id: Copy + PartialEq + 'a>(
    tabs: impl Iterator<Item = &'a (Id, Tab)>,
    front: Option<Id>,
) -> (Vec<String>, Option<String>) {
    let mut paths = Vec::new();
    let mut active = None;
    for (id, tab) in tabs.filter(|(_, tab)| tab.kind == Kind::File && !tab.key.is_empty()) {
        if front == Some(*id) {
            active = Some(tab.key.clone());
        }
        paths.push(tab.key.clone());
    }
    (paths, active)
}

impl Shell {
    /// Read the dock now, for the message about to be sent. In Aurora Chat the
    /// dock shows no file tabs, and a closed panel has none in front.
    pub fn tell_open_files(&self, link: &EngineLink, chat: &str, cx: &mut Context<Self>) {
        let (paths, active) = self.dock.as_ref().map_or_else(Default::default, |dock| {
            let dock = dock.read(cx);
            files(dock.tabs(), dock.active())
        });
        link.set_open_files(chat, paths, active);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tab(kind: Kind, key: &str) -> Tab {
        let mut tab = Tab::panel(kind);
        tab.key = key.into();
        tab
    }

    #[test]
    fn the_file_tabs_go_in_their_order_and_only_a_file_in_front_is_named() {
        let tabs = [
            (1, tab(Kind::File, "E:\\shop\\b.ts")),
            (2, tab(Kind::Review, "")),
            (3, tab(Kind::File, "E:\\shop\\a.ts")),
        ];
        let paths = vec!["E:\\shop\\b.ts".to_string(), "E:\\shop\\a.ts".to_string()];
        assert_eq!(files(tabs.iter(), Some(3)), (paths.clone(), Some(paths[1].clone())));
        // Another tab in front, or the panel closed (nothing in front).
        assert_eq!(files(tabs.iter(), Some(2)), (paths.clone(), None));
        assert_eq!(files(tabs.iter(), None), (paths, None));
    }
}
