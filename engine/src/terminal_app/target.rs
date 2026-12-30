//! Everything on screen that does something when clicked.
//!
//! One list for the mouse and the keyboard: a layout places targets, the
//! pointer lights the one under it, ↑ ↓ walk the same ones, and a click or
//! Enter runs it (`App::click`). Nothing is a keyboard-only or a mouse-only
//! control.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    /// The checklist's line in the corner, and its open list: open or close.
    Checklist,
    /// Turn N's work card title: fold or unfold.
    Card(usize),
    /// Step M of turn N, and every line of it while open: open or close.
    Step(usize, usize),
    /// "show all" under an opened step that holds more than is shown.
    ShowAll(usize, usize),
    /// The running command's row: send it to the background.
    Background,
    /// The Agent / Plan word in the box.
    Mode,
    /// The model's name in the box: the model list.
    Model,
    /// "/ commands" on the bottom line.
    Slash,
    /// "? help" on the bottom line.
    Help,
    /// Row N of the command list.
    Command(usize),
}
