//! Chromium inside the window, drawn off screen: the browser tab, and the engine's
//! browser tools driving it. `examples/lab` is the program that tests it alone.
#![allow(dead_code)]

pub mod agent;
pub mod engine;
pub mod surface;
pub mod tab;

/// What CEF's bootstrap hands the program.
pub use cef::sys::HINSTANCE;
