//! What is on the phone's screen, as elements: the window's accessibility
//! tree, read with `uiautomator dump`.
//!
//! This is what lets the agent tap "Place order" instead of guessing that it
//! sits at (720, 2920). Every element carries its label (text, or the
//! content description a Flutter or Compose app publishes), its id when the
//! app gave one, and its centre in SCREEN coordinates: the coordinates of the
//! screenshot `phone_screen` returns, which are also what `phone_touch` takes.

use quick_xml::events::Event;
use quick_xml::Reader;
use serde::Serialize;

/// One element worth naming.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Element {
    /// What it says: its text, else its content description.
    pub label: String,
    /// The app's id for it, short form (`checkout_button`), when it has one.
    pub id: Option<String>,
    /// `button`, `field`, `text`, `image`, `switch`, `checkbox`, `list`, `view`…
    pub kind: String,
    /// Bounds in DEVICE pixels: left, top, right, bottom.
    pub bounds: [i32; 4],
    pub clickable: bool,
    pub long_clickable: bool,
    pub scrollable: bool,
    pub editable: bool,
    pub enabled: bool,
    pub focused: bool,
    pub checked: Option<bool>,
    pub selected: bool,
}

impl Element {
    #[must_use]
    pub fn center(&self) -> (i32, i32) {
        ((self.bounds[0] + self.bounds[2]) / 2, (self.bounds[1] + self.bounds[3]) / 2)
    }

    #[must_use]
    pub fn width(&self) -> i32 {
        self.bounds[2] - self.bounds[0]
    }

    #[must_use]
    pub fn height(&self) -> i32 {
        self.bounds[3] - self.bounds[1]
    }

    fn actionable(&self) -> bool {
        self.clickable || self.long_clickable || self.scrollable || self.editable || self.checked.is_some()
    }
}

/// Read a `uiautomator dump` into the elements worth naming: anything with a
/// label, and anything that can be acted on. Containers with neither (the
/// layout's own boxes) are dropped; they would bury the list.
pub fn parse(xml: &str) -> Result<Vec<Element>, String> {
    let start = xml
        .find("<?xml")
        .or_else(|| xml.find("<hierarchy"))
        .ok_or_else(|| first_line_error(xml))?;
    let mut reader = Reader::from_str(&xml[start..]);
    let mut out = Vec::new();
    loop {
        match reader.read_event() {
            Ok(Event::Start(node)) | Ok(Event::Empty(node)) => {
                if node.name().as_ref() != b"node" {
                    continue;
                }
                let mut attrs = std::collections::HashMap::new();
                for attr in node.attributes().flatten() {
                    let key = String::from_utf8_lossy(attr.key.as_ref()).to_string();
                    let value = attr.unescape_value().map(|v| v.to_string()).unwrap_or_default();
                    attrs.insert(key, value);
                }
                if let Some(element) = element_from(&attrs) {
                    out.push(element);
                }
            }
            Ok(Event::Eof) => break,
            Ok(_) => {}
            Err(error) => return Err(format!("the screen's element tree could not be read: {error}")),
        }
    }
    Ok(out)
}

/// `uiautomator` prints its errors where the XML would be
/// ("ERROR: could not get idle state."); hand that back whole.
fn first_line_error(output: &str) -> String {
    let line = output.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("no output");
    if line.contains("idle state") {
        "the screen never stopped moving long enough to read its elements (an endless animation does this). The screenshot still shows it; tap by position, or pause the animation.".into()
    } else {
        format!("the screen's elements could not be read: {line}")
    }
}

fn element_from(attrs: &std::collections::HashMap<String, String>) -> Option<Element> {
    let get = |k: &str| attrs.get(k).map(String::as_str).unwrap_or("");
    let flag = |k: &str| get(k) == "true";
    let bounds = parse_bounds(get("bounds"))?;
    if bounds[2] <= bounds[0] || bounds[3] <= bounds[1] {
        return None;
    }
    let text = get("text").trim();
    let desc = get("content-desc").trim();
    let label = if !text.is_empty() { text } else { desc };
    let class = get("class");
    let id = get("resource-id")
        .rsplit_once(":id/")
        .map(|(_, short)| short.to_string())
        .or_else(|| Some(get("resource-id").to_string()))
        .filter(|s| !s.is_empty());
    let editable = class.ends_with("EditText") || class.contains("TextField");
    let checkable = flag("checkable");
    let element = Element {
        label: label.replace('\n', " "),
        id,
        kind: kind_of(class, flag("clickable"), editable, checkable, flag("scrollable"), !label.is_empty()),
        bounds,
        clickable: flag("clickable"),
        long_clickable: flag("long-clickable"),
        scrollable: flag("scrollable"),
        editable,
        enabled: get("enabled") != "false",
        focused: flag("focused"),
        checked: checkable.then(|| flag("checked")),
        selected: flag("selected"),
    };
    (!element.label.is_empty() || element.actionable()).then_some(element)
}

fn kind_of(class: &str, clickable: bool, editable: bool, checkable: bool, scrollable: bool, labelled: bool) -> String {
    let short = class.rsplit('.').next().unwrap_or(class);
    let kind = if editable {
        "field"
    } else if short.contains("Switch") || short.contains("Toggle") {
        "switch"
    } else if short.contains("CheckBox") || (checkable && !clickable) {
        "checkbox"
    } else if short.contains("RadioButton") {
        "radio"
    } else if short.contains("Button") || (clickable && labelled) {
        "button"
    } else if short.contains("Image") {
        "image"
    } else if scrollable || short.contains("RecyclerView") || short.contains("ListView") || short.contains("ScrollView") {
        "list"
    } else if short.contains("TextView") || labelled {
        "text"
    } else if clickable {
        "button"
    } else {
        "view"
    };
    kind.to_string()
}

/// `[0,0][1080,2424]` → `[0, 0, 1080, 2424]`.
fn parse_bounds(value: &str) -> Option<[i32; 4]> {
    let numbers: Vec<i32> = value
        .split(|c: char| !(c.is_ascii_digit() || c == '-'))
        .filter(|s| !s.is_empty())
        .filter_map(|s| s.parse().ok())
        .collect();
    (numbers.len() == 4).then(|| [numbers[0], numbers[1], numbers[2], numbers[3]])
}

/// How well one element answers a `target`: 0 exact label, 1 exact id,
/// 2 label starts with it, 3 label or id contains it, 4 every word is in the
/// label somewhere ("anker cable" finds "Anker 322 USB-C Cable"). `None`: no
/// match.
fn match_rank(element: &Element, wanted: &str) -> Option<u8> {
    let wanted = wanted.trim().to_lowercase();
    if wanted.is_empty() {
        return None;
    }
    let label = element.label.to_lowercase();
    let id = element.id.as_deref().unwrap_or("").to_lowercase();
    if label == wanted {
        Some(0)
    } else if !id.is_empty() && id == wanted {
        Some(1)
    } else if label.starts_with(&wanted) {
        Some(2)
    } else if label.contains(&wanted) || (!id.is_empty() && id.contains(&wanted)) {
        Some(3)
    } else if wanted.split_whitespace().count() > 1 && wanted.split_whitespace().all(|word| label.contains(word)) {
        Some(4)
    } else {
        None
    }
}

/// The element holding the keyboard focus: a text field if one is focused,
/// else the smallest focused element.
///
/// Not "the focused EditText": a Flutter app can publish its text box as an
/// `android.widget.Button` (seen live in the G&P shop's search box, focused,
/// keyboard open, class Button). The window's own root is focused too, but
/// carries no label and no action, so [`parse`] already dropped it.
#[must_use]
pub fn focused_field(elements: &[Element]) -> Option<&Element> {
    let focused = elements.iter().filter(|e| e.focused);
    let area = |e: &&Element| i64::from(e.width()) * i64::from(e.height());
    elements
        .iter()
        .filter(|e| e.focused && e.editable)
        .min_by_key(area)
        .or_else(|| focused.min_by_key(area))
}

/// The elements matching `wanted`, best first. Among equals, an enabled
/// element that can be acted on comes before one that cannot, then screen
/// order (top to bottom).
#[must_use]
pub fn find<'a>(elements: &'a [Element], wanted: &str) -> Vec<&'a Element> {
    let mut hits: Vec<(u8, bool, usize, &Element)> = elements
        .iter()
        .enumerate()
        .filter_map(|(i, e)| match_rank(e, wanted).map(|r| (r, !(e.enabled && e.actionable()), i, e)))
        .collect();
    hits.sort_by_key(|(rank, passive, index, _)| (*rank, *passive, *index));
    hits.into_iter().map(|(_, _, _, e)| e).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const DUMP: &str = r#"<?xml version='1.0' encoding='UTF-8' standalone='yes' ?><hierarchy rotation="0"><node index="0" text="" resource-id="" class="android.widget.FrameLayout" package="shop.app" content-desc="" checkable="false" checked="false" clickable="false" enabled="true" focusable="false" focused="false" scrollable="false" long-clickable="false" password="false" selected="false" bounds="[0,0][1080,2424]"><node index="0" text="" resource-id="" class="android.view.View" package="shop.app" content-desc="Place order" checkable="false" checked="false" clickable="true" enabled="true" focusable="true" focused="false" scrollable="false" long-clickable="false" password="false" selected="false" bounds="[40,2300][1040,2400]" /><node index="1" text="Street &amp; house" resource-id="shop.app:id/street" class="android.widget.EditText" package="shop.app" content-desc="" checkable="false" checked="false" clickable="true" enabled="true" focusable="true" focused="true" scrollable="false" long-clickable="true" password="false" selected="false" bounds="[40,600][1040,720]" /><node index="2" text="Use my G&amp;P Credit" resource-id="" class="android.widget.Switch" package="shop.app" content-desc="" checkable="true" checked="false" clickable="true" enabled="true" focusable="true" focused="false" scrollable="false" long-clickable="false" password="false" selected="false" bounds="[40,900][1040,980]" /><node index="3" text="Place order (disabled copy)" resource-id="" class="android.widget.Button" package="shop.app" content-desc="" checkable="false" checked="false" clickable="true" enabled="false" focusable="true" focused="false" scrollable="false" long-clickable="false" password="false" selected="false" bounds="[0,0][10,10]" /></node></hierarchy>UI hierchary dumped to: /dev/tty"#;

    #[test]
    fn keeps_what_can_be_named_or_acted_on_and_drops_bare_layout() {
        let elements = parse(DUMP).unwrap();
        let labels: Vec<&str> = elements.iter().map(|e| e.label.as_str()).collect();
        assert_eq!(labels, ["Place order", "Street & house", "Use my G&P Credit", "Place order (disabled copy)"]);
        let place = &elements[0];
        assert_eq!(place.kind, "button", "a Flutter label on a clickable View is a button");
        assert_eq!(place.center(), (540, 2350));
        let street = &elements[1];
        assert_eq!((street.kind.as_str(), street.id.as_deref(), street.focused), ("field", Some("street"), true));
        assert_eq!(elements[2].kind, "switch");
        assert_eq!(elements[2].checked, Some(false));
        assert!(!elements[3].enabled);
    }

    #[test]
    fn a_target_prefers_the_exact_label_and_the_live_control() {
        let elements = parse(DUMP).unwrap();
        let hits = find(&elements, "place order");
        assert_eq!(hits[0].label, "Place order");
        assert_eq!(hits.len(), 2);
        assert_eq!(find(&elements, "street")[0].label, "Street & house", "by id or by words");
        assert!(find(&elements, "checkout").is_empty());
        assert_eq!(find(&elements, "credit use")[0].label, "Use my G&P Credit", "every word, any order");
        assert!(find(&elements, "credit refund").is_empty(), "every word must be there");
    }

    #[test]
    fn the_focused_field_is_found_even_when_the_app_calls_it_a_button() {
        let elements = parse(DUMP).unwrap();
        assert_eq!(focused_field(&elements).unwrap().label, "Street & house");
        // The shop's search box, as the live dump had it.
        let flutter = parse(r#"<hierarchy><node text="macbook" class="android.widget.Button" clickable="true" enabled="true" focusable="true" focused="true" bounds="[56,140][1384,322]" /><node text="Filters" class="android.widget.Button" clickable="true" enabled="true" focused="false" bounds="[0,400][300,500]" /></hierarchy>"#).unwrap();
        assert_eq!(focused_field(&flutter).unwrap().label, "macbook");
        let none = parse(r#"<hierarchy><node text="Filters" class="android.widget.Button" clickable="true" enabled="true" focused="false" bounds="[0,400][300,500]" /></hierarchy>"#).unwrap();
        assert!(focused_field(&none).is_none());
    }

    #[test]
    fn uiautomator_errors_come_back_as_sentences() {
        let err = parse("ERROR: could not get idle state.\n").unwrap_err();
        assert!(err.contains("never stopped moving"), "{err}");
        let err = parse("Killed\n").unwrap_err();
        assert!(err.contains("Killed"), "{err}");
    }
}
