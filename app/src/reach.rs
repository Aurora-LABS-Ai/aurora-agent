//! A clickable row or cell reached with Tab, as today's buttons are
//! (`IconRail.tsx`, `LeftRail.tsx`): Enter or Space presses it, and while the
//! keyboard is on it, it carries a fill of its own. A click leaves the keyboard
//! where it was.

use gpui_kit::{Hsla, InteractiveElement, MouseButton, Stateful, Styled as _};

pub fn reachable<E>(element: Stateful<E>, fill: Hsla) -> Stateful<E>
where
    E: InteractiveElement + gpui_kit::ParentElement,
{
    element
        .tab_index(0)
        .focus_visible(move |style| style.bg(fill))
        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
}
