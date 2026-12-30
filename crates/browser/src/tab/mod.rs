//! The browser tab as today's window has it, on any [`web::Web`].
pub mod address;
pub mod cef;
pub mod devices;
pub mod driving;
pub mod tablet;
mod view;
pub mod window;
pub mod web;

pub use view::{BrowserTab, Server, TabEvent};
