//! What a crash leaves behind: the engine's hook writes the panic's one line to
//! aurora.log; this adds what the person last did (its name only, never its
//! words) and the call stack.

use std::backtrace::Backtrace;
use std::sync::Mutex;

use crate::app_log;

static LAST_ACTION: Mutex<&str> = Mutex::new("started");

pub fn note(action: &'static str) {
    if let Ok(mut last) = LAST_ACTION.lock() {
        *last = action;
    }
}

/// Call after `app_log::use_sample_log`.
pub fn install() {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        previous(info);
        let last = LAST_ACTION.try_lock().map(|last| *last).unwrap_or("unknown");
        // The place, never the panic's own words: a text-slicing panic quotes
        // the text it was slicing.
        let place = info
            .location()
            .map_or_else(|| "unknown place".to_string(), ToString::to_string);
        app_log::append(
            "PANIC",
            &format!("panic at {place}\nlast action: {last}\n{}", Backtrace::force_capture()),
        );
    }));
}
