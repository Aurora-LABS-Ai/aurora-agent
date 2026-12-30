//! "The agent is driving": what to say, and for how long. Today's rules
//! (`useAgentBrowserDriving.ts`): a fast call stays visible 700 ms, and a lost
//! "finished" signal cannot leave the sign up for ever.
use crate::surface::hand::Shape;
use std::time::{Duration, Instant};

pub const MIN_VISIBLE: Duration = Duration::from_millis(700); // theme-exempt: how long a status stays readable
const MAX_DRIVING: Duration = Duration::from_secs(60); // theme-exempt: safety limit on a status

pub fn label(tool: &str) -> &'static str {
    match tool {
        "browser_status" => "Checking the page",
        "browser_navigate" => "Opening a page",
        "browser_view" | "browser_page_outline" => "Reading the page",
        "browser_screenshot" => "Taking a screenshot",
        "browser_get_console_logs" => "Reading the console",
        "browser_inspect_element" => "Inspecting an element",
        "browser_click" => "Clicking",
        "browser_fill" | "browser_type" => "Typing",
        "browser_scroll" => "Scrolling",
        "browser_set_viewport" => "Changing the screen size",
        "browser_emulate_media" => "Changing the page theme",
        "browser_press_key" => "Pressing a key",
        "browser_hover" => "Hovering",
        "browser_a11y_tree" => "Reading the page structure",
        "browser_wait_for" => "Waiting for the page",
        "browser_evaluate" => "Running a script",
        _ => "Working in the page",
    }
}

/// How the agent's pointer looks while this tool runs.
pub fn shape(tool: &str) -> Shape {
    match tool {
        "browser_scroll" => Shape::Wheel,
        "browser_click" | "browser_fill" | "browser_type" | "browser_press_key" | "browser_hover" => Shape::Arrow,
        _ => Shape::Dots,
    }
}

/// "Clicking Save": the tool's words and the thing's name.
pub fn at_thing(tool: &str, what: Option<&str>) -> String {
    let Some(what) = what else { return label(tool).to_string() };
    match tool {
        "browser_click" => format!("Clicking {what}"),
        "browser_hover" => format!("Hovering over {what}"),
        "browser_fill" | "browser_type" | "browser_press_key" => format!("Typing in {what}"),
        _ => label(tool).to_string(),
    }
}

#[derive(Default)]
pub struct Driving {
    tool: Option<String>,
    started: Option<Instant>,
    /// When the sign comes down.
    until: Option<Instant>,
}

impl Driving {
    pub fn begin(&mut self, tool: &str, now: Instant) {
        self.tool = Some(tool.into());
        self.started = Some(now);
        self.until = Some(now + MAX_DRIVING);
    }

    /// A late end of a call already replaced changes nothing.
    pub fn end(&mut self, tool: &str, now: Instant) {
        if self.tool.as_deref() == Some(tool) {
            let earliest = self.started.map_or(now, |started| started + MIN_VISIBLE);
            self.until = Some(earliest.max(now));
        }
    }

    /// The tool the sign is up for.
    pub fn tool(&self) -> Option<&str> {
        self.tool.as_deref()
    }

    /// The sign's words at `now`, and how long until it has to be looked at again.
    pub fn at(&mut self, now: Instant) -> Option<(&'static str, Duration)> {
        let until = self.until?;
        if now >= until {
            *self = Self::default();
            return None;
        }
        Some((label(self.tool.as_deref()?), until - now))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fast_call_stays_readable_and_a_stale_end_is_ignored() {
        let now = Instant::now();
        let ms = |n| now + Duration::from_millis(n); // theme-exempt: test times
        let mut driving = Driving::default();
        driving.begin("browser_status", now);
        driving.end("browser_status", ms(40));
        assert_eq!(driving.at(ms(600)).map(|s| s.0), Some("Checking the page"));
        assert_eq!(driving.at(ms(701)), None);
        driving.begin("browser_click", ms(800));
        driving.begin("browser_fill", ms(810));
        driving.end("browser_click", ms(820));
        assert_eq!(driving.at(ms(5_000)).map(|s| s.0), Some("Typing"));
        assert_eq!(driving.at(ms(61_000)), None);
    }
}
