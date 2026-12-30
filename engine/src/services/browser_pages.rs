//! What the `browser_*` tools need from a browser, whichever draws it.
//!
//! Today's desktop app answers with [`browser_runtime`]'s `BrowserManager` (a
//! native WebView2 child window). The native window answers with its own
//! browser. The tools hold `Arc<dyn BrowserPages>` and cannot tell which.
//!
//! A host supplies the window side and one raw DevTools call; everything built
//! on that call is here, once, as default methods.
//!
//! [`browser_runtime`]: crate::services

use std::sync::Arc;
use std::time::{Duration, SystemTime};

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use uuid::Uuid;

/// Default ceiling for one page read.
pub const DEFAULT_RESULT_TIMEOUT: Duration = Duration::from_secs(30);

tokio::task_local! {
    /// The conversation whose browser tool is running (set by `halo`).
    pub static CALLER: String;
}

/// Which conversation is using the browser right now, inside a browser tool.
/// A host that gives each agent its own page reads this; `BrowserManager` has
/// one page for everyone and does not.
pub fn caller() -> Option<String> {
    CALLER.try_with(Clone::clone).ok()
}

/// Whether this process's browser gives each conversation its own page.
static OWN_PAGES: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// A browser with a page per conversation says so once, so what the tools
/// remember about "the page" is remembered per conversation too.
pub fn each_caller_has_its_own_page() {
    OWN_PAGES.store(true, std::sync::atomic::Ordering::Relaxed);
}

/// Whose record to use: the caller's where pages are per caller, else the one.
pub fn record_key() -> String {
    if OWN_PAGES.load(std::sync::atomic::Ordering::Relaxed) {
        caller().unwrap_or_default()
    } else {
        String::new()
    }
}

#[async_trait]
pub trait BrowserPages: Send + Sync {
    // ---- The window side -------------------------------------------------
    fn has_window(&self, label: &str) -> bool;
    fn is_visible(&self, label: &str) -> bool;
    /// Ask the window to open the agent's browser.
    fn request_open_agent_browser(&self, url: Option<&str>) -> Result<(), String>;
    /// Ask the window to size the page to `width`×`height`, or back to the panel.
    fn request_browser_frame(&self, width: Option<f64>, height: Option<f64>);
    /// Ask the window to show the page as a named device.
    fn request_browser_device(&self, device: &str);
    /// The "agent is driving" sign.
    fn signal_panel_activity(&self, tool: &str, active: bool);
    /// The agent's own navigate, which keeps the viewport it set.
    fn navigate_keeping_viewport(&self, label: &str, url: &str) -> Result<(), String>;
    fn current_url(&self, label: &str) -> Result<String, String>;
    async fn live_url(&self, label: &str) -> Option<String>;

    // ---- The device the page is shown as ----------------------------------
    fn device(&self, _label: &str) -> Option<DeviceSpec> {
        None
    }
    fn forget_device(&self, _label: &str) {}
    fn reset_frame_scale(&self, _label: &str) {}
    /// Painted pixels per CSS pixel, to aim input at a shrunk page.
    fn input_scale(&self, _label: &str) -> f64 {
        1.0
    }

    // ---- The page, over DevTools ------------------------------------------
    fn devtools_available(&self) -> bool;
    async fn call_devtools(
        &self,
        label: &str,
        method: &str,
        params: Value,
    ) -> Result<Value, String>;

    /// What the page raised since the last tool call, each already answered
    /// by the browser (a dialog, a refused permission). Added to the end of the
    /// tool's answer, so the agent knows. None for a browser that shows the
    /// person its dialogs itself.
    fn page_notices(&self) -> Vec<String> {
        Vec::new()
    }

    /// Tools only this browser can offer. They are registered beside the
    /// `browser_*` ones; a browser with none leaves the roster as it is.
    fn extra_tools(self: Arc<Self>) -> Vec<Arc<dyn crate::agent_runtime::tool_executor::ToolExecutor>> {
        Vec::new()
    }

    /// The web search's browser rung, where this browser can be one.
    fn page_source(self: Arc<Self>) -> Option<Arc<dyn crate::websearch::PageSource>> {
        None
    }

    async fn eval_with_result(
        &self,
        label: &str,
        expression: &str,
    ) -> Result<BrowserResult, String> {
        self.eval_with_result_within(label, expression, DEFAULT_RESULT_TIMEOUT)
            .await
    }

    async fn eval_with_result_within(
        &self,
        label: &str,
        expression: &str,
        timeout: Duration,
    ) -> Result<BrowserResult, String> {
        Ok(
            match self
                .devtools_evaluate(label, expression, timeout.as_millis() as u64)
                .await
            {
                Ok(value) => BrowserResult {
                    ok: true,
                    value: Some(value),
                    error: None,
                },
                Err(error) => BrowserResult {
                    ok: false,
                    value: None,
                    error: Some(error),
                },
            },
        )
    }

    /// Show the agent's pointer going to `(x, y)`, about to `press` there or
    /// only to rest on it. `what` describes the element, when the tool knows it.
    /// A browser of its own window can draw it over the page; here it is drawn
    /// in the page. It must never be the reason an action does not run.
    async fn show_pointer(&self, label: &str, x: f64, y: f64, press: bool, what: Option<&str>) {
        let _ = what;
        let _ = self
            .eval_with_result(label, &crate::tools::browser::pointer::point_at_xy_expr(x, y, press))
            .await;
    }

    /// Take the pointer out of the page: before a picture of it, or when nothing
    /// is hovered any more.
    async fn hide_pointer(&self, label: &str) {
        let _ = self
            .eval_with_result(label, &crate::tools::browser::pointer::hide_expr())
            .await;
    }

    /// The view, or one element cropped out of it, from the DevTools channel.
    async fn screenshot(
        &self,
        label: &str,
        selector: Option<&str>,
    ) -> Result<BrowserResult, String> {
        use base64::Engine;
        let cleaned = selector.map(sanitize_selector);
        let clip = match cleaned.as_deref().filter(|s| !s.is_empty()) {
            Some(sel) => Some(self.element_viewport_rect(label, sel).await?),
            None => None,
        };
        let response = self
            .call_devtools(label, "Page.captureScreenshot", json!({ "format": "png" }))
            .await?;
        let data = response
            .get("data")
            .and_then(Value::as_str)
            .ok_or_else(|| "the browser returned no image data".to_string())?;
        let png = base64::engine::general_purpose::STANDARD
            .decode(data)
            .map_err(|err| format!("the capture was not valid base64: {err}"))?;
        Ok(match clip {
            None => finalize_screenshot(png, "native"),
            Some(rect) => {
                finalize_screenshot(crop_png_to_viewport_rect(&png, &rect)?, "native-crop")
            }
        })
    }

    /// Evaluate `expression` through `Runtime.evaluate` and return its value.
    ///
    /// Different from [`Self::eval_with_result`] in two ways that matter for
    /// the tools that reach for it. It does not need the injected
    /// `window.__aurora` bridge, so it answers on pages where that bridge is
    /// absent (an error page, a page mid-navigation, a `file://` origin off
    /// Windows). And a thrown exception comes back with the browser's own
    /// `exceptionDetails` — the message AND the line/column it happened at —
    /// where the bridge only has `String(err)`.
    ///
    /// Promises are awaited; the result must be JSON-serialisable
    /// (`returnByValue`). A DOM node or a function comes back as `Value::Null`
    /// with its `type`/`className` in the error message rather than as `{}`.
    async fn devtools_evaluate(
        &self,
        label: &str,
        expression: &str,
        timeout_ms: u64,
    ) -> Result<Value, String> {
        let response = self
            .call_devtools(
                label,
                "Runtime.evaluate",
                json!({
                    "expression": expression,
                    "returnByValue": true,
                    "awaitPromise": true,
                    "userGesture": true,
                    "timeout": timeout_ms,
                }),
            )
            .await?;
        if let Some(details) = response.get("exceptionDetails") {
            return Err(describe_exception(details));
        }
        let result = response.get("result").cloned().unwrap_or(Value::Null);
        if let Some(value) = result.get("value") {
            return Ok(value.clone());
        }
        // No `value` means the result was not serialisable by value. Say what
        // it was rather than handing back an empty object that reads as "the
        // expression returned nothing".
        let kind = result
            .get("subtype")
            .or_else(|| result.get("type"))
            .and_then(Value::as_str)
            .unwrap_or("undefined");
        if kind == "undefined" {
            return Ok(Value::Null);
        }
        let class = result
            .get("className")
            .and_then(Value::as_str)
            .map(|c| format!(" ({c})"))
            .unwrap_or_default();
        Err(format!(
            "the expression returned a {kind}{class}, which cannot be sent back as JSON. Return \
             plain data instead: strings, numbers, arrays and objects — for a DOM node, return \
             its outerHTML, textContent or attributes."
        ))
    }

    /// Inspect a single element and return tag, attributes, bounding
    /// rect, computed text, and a small subset of computed styles.
    async fn inspect_element(&self, label: &str, selector: &str) -> Result<BrowserResult, String> {
        let selector = sanitize_selector(selector);
        let expr = format!(
            r#"(() => {{
                const el = document.querySelector({s});
                if (!el) return null;
                const r = el.getBoundingClientRect();
                const cs = window.getComputedStyle(el);
                const attrs = {{}};
                for (const a of el.attributes) attrs[a.name] = a.value;
                const hasValue = 'value' in el;
                const selectedOptions = el.tagName === 'SELECT'
                    ? Array.from(el.selectedOptions || []).map((option) => ({{
                        value: String(option.value || '').slice(0, 400),
                        text: String(option.textContent || '').trim().slice(0, 400),
                    }}))
                    : null;
                return {{
                    tagName: el.tagName.toLowerCase(),
                    id: el.id || null,
                    className: typeof el.className === 'string' ? el.className : null,
                    text: String(el.innerText || el.textContent || '').trim().slice(0, 2000),
                    value: hasValue ? String(el.value ?? '').slice(0, 2000) : null,
                    checked: typeof el.checked === 'boolean' ? el.checked : null,
                    selected: typeof el.selected === 'boolean' ? el.selected : null,
                    selectedOptions,
                    disabled: typeof el.disabled === 'boolean' ? el.disabled : null,
                    readOnly: typeof el.readOnly === 'boolean' ? el.readOnly : null,
                    role: el.getAttribute('role'),
                    ariaLabel: el.getAttribute('aria-label'),
                    boundingRect: {{ x: r.x, y: r.y, width: r.width, height: r.height }},
                    attributes: attrs,
                    visible: r.width > 0 && r.height > 0 && cs.visibility !== 'hidden' && cs.display !== 'none',
                    computedStyles: {{
                        display: cs.display, visibility: cs.visibility, opacity: cs.opacity,
                        color: cs.color, backgroundColor: cs.backgroundColor,
                        fontSize: cs.fontSize, fontWeight: cs.fontWeight,
                    }}
                }};
            }})()"#,
            s = json!(selector)
        );
        self.eval_with_result(label, &expr).await
    }

    /// Drain a slice of the rolling console buffer maintained by
    /// `BROWSER_INIT_SCRIPT`. `level` filters by severity, `since_ms`
    /// drops entries older than that wall-clock cutoff.
    async fn get_console_logs(
        &self,
        label: &str,
        level: Option<&str>,
        since_ms: Option<u64>,
    ) -> Result<BrowserResult, String> {
        let level_arg = level
            .map(|l| json!(l).to_string())
            .unwrap_or_else(|| "null".into());
        let since_arg = since_ms
            .map(|s| s.to_string())
            .unwrap_or_else(|| "null".into());
        let expr = format!(
            "window.__aurora.getLogs({lvl}, {since})",
            lvl = level_arg,
            since = since_arg
        );
        self.eval_with_result(label, &expr).await
    }

    /// Set the value of an input / textarea / contentEditable matching
    /// `selector` and dispatch the `input` and `change` events so
    /// frameworks (React, Vue, Svelte) actually pick the change up.
    /// Optionally submits the enclosing `<form>`.
    async fn fill(
        &self,
        label: &str,
        selector: &str,
        value: &str,
        submit: bool,
    ) -> Result<BrowserResult, String> {
        let selector = sanitize_selector(selector);
        let expr = format!(
            r#"(() => {{
                const el = document.querySelector({s});
                if (!el) throw new Error('no element matches ' + {s});
                const v = {v};
                if (el.isContentEditable) {{
                    el.textContent = v;
                }} else {{
                    const setter = Object.getOwnPropertyDescriptor(el.__proto__, 'value');
                    if (setter && setter.set) setter.set.call(el, v); else el.value = v;
                }}
                el.dispatchEvent(new Event('input', {{ bubbles: true }}));
                el.dispatchEvent(new Event('change', {{ bubbles: true }}));
                if ({submit}) {{
                    const form = el.closest('form');
                    if (form) form.requestSubmit ? form.requestSubmit() : form.submit();
                }}
                return {{ ok: true, selector: {s} }};
            }})()"#,
            s = json!(selector),
            v = json!(value),
            submit = if submit { "true" } else { "false" },
        );
        self.eval_with_result(label, &expr).await
    }

    /// Scroll the page in a direction (`"up"`, `"down"`, `"top"`,
    /// `"bottom"`) or to an element by CSS selector. Returns the
    /// before/after scroll offsets plus a viewport summary so the
    /// chat-card view can render a meaningful "scrolled X to Y"
    /// status without a follow-up tool call.
    async fn scroll(
        &self,
        label: &str,
        direction: Option<&str>,
        selector: Option<&str>,
        amount_px: Option<i64>,
    ) -> Result<BrowserResult, String> {
        // Default delta for a relative scroll: ~80% viewport height,
        // matching how PageDown behaves in Chrome. Clamped to a sane
        // range so an agent that passes a wildly negative number can
        // still recover.
        let amount = amount_px.unwrap_or(0).clamp(-50_000, 50_000);
        let dir = direction.unwrap_or("down");
        let cleaned_selector = selector.map(sanitize_selector);
        let expr = if let Some(sel) = cleaned_selector.as_deref().filter(|s| !s.is_empty()) {
            format!(
                r#"(() => {{
                    const sel = {s};
                    const el = document.querySelector(sel);
                    if (!el) throw new Error('no element matches ' + sel);
                    const before = {{ x: window.scrollX, y: window.scrollY }};
                    el.scrollIntoView({{ behavior: 'instant', block: 'center', inline: 'center' }});
                    return {{
                        ok: true,
                        mode: 'to_selector',
                        selector: sel,
                        before,
                        after: {{ x: window.scrollX, y: window.scrollY }},
                        viewport: {{
                            width: window.innerWidth,
                            height: window.innerHeight,
                            documentHeight: document.documentElement.scrollHeight,
                        }},
                        atTop: window.scrollY <= 0,
                        atBottom: (window.innerHeight + window.scrollY) >= (document.documentElement.scrollHeight - 1),
                    }};
                }})()"#,
                s = json!(sel),
            )
        } else {
            format!(
                r#"(() => {{
                    const before = {{ x: window.scrollX, y: window.scrollY }};
                    const dir = {d};
                    const delta = {amt};
                    const vh = window.innerHeight;
                    let dy = 0;
                    if (dir === 'top') {{ window.scrollTo({{ top: 0, behavior: 'instant' }}); }}
                    else if (dir === 'bottom') {{ window.scrollTo({{ top: document.documentElement.scrollHeight, behavior: 'instant' }}); }}
                    else {{
                        dy = delta !== 0 ? delta : Math.round(vh * 0.8);
                        if (dir === 'up') dy = -Math.abs(dy);
                        else dy = Math.abs(dy);
                        window.scrollBy({{ top: dy, behavior: 'instant' }});
                    }}
                    const after = {{ x: window.scrollX, y: window.scrollY }};
                    return {{
                        ok: true,
                        mode: 'direction',
                        direction: dir,
                        deltaY: after.y - before.y,
                        before,
                        after,
                        viewport: {{
                            width: window.innerWidth,
                            height: window.innerHeight,
                            documentHeight: document.documentElement.scrollHeight,
                        }},
                        atTop: after.y <= 0,
                        atBottom: (window.innerHeight + after.y) >= (document.documentElement.scrollHeight - 1),
                    }};
                }})()"#,
                d = json!(dir),
                amt = amount,
            )
        };
        self.eval_with_result(label, &expr).await
    }

    /// The element's rectangle in viewport CSS pixels, plus the viewport size
    /// the rectangle is measured against.
    ///
    /// Scrolls the element into view first (instantly), then re-reads the
    /// rectangle, so the answer describes where the element IS in the frame
    /// about to be captured rather than where it was before the scroll.
    async fn element_viewport_rect(
        &self,
        label: &str,
        selector: &str,
    ) -> Result<ViewportRect, String> {
        let expr = format!(
            r#"(() => {{
                const el = document.querySelector({s});
                if (!el) return {{ found: false }};
                try {{ el.scrollIntoView({{ behavior: 'instant', block: 'center', inline: 'center' }}); }} catch (e) {{}}
                const r = el.getBoundingClientRect();
                const cs = getComputedStyle(el);
                const hidden = cs.display === 'none' || cs.visibility === 'hidden' || cs.opacity === '0';
                return {{
                    found: true,
                    x: r.left, y: r.top, width: r.width, height: r.height,
                    viewport_width: window.innerWidth, viewport_height: window.innerHeight,
                    hidden,
                }};
            }})()"#,
            s = json!(selector)
        );
        let result = self.eval_with_result(label, &expr).await?;
        if !result.ok {
            return Err(result
                .error
                .unwrap_or_else(|| "the page could not locate the element".into()));
        }
        let value = result.value.unwrap_or(Value::Null);
        if value.get("found").and_then(Value::as_bool) != Some(true) {
            return Err(format!(
                "no element matches `{selector}`. Run browser_view to get selectors that exist on \
                 this page."
            ));
        }
        let f = |key: &str| value.get(key).and_then(Value::as_f64).unwrap_or(0.0);
        let rect = ViewportRect {
            x: f("x"),
            y: f("y"),
            width: f("width"),
            height: f("height"),
            viewport_width: f("viewport_width"),
            viewport_height: f("viewport_height"),
        };
        if value.get("hidden").and_then(Value::as_bool) == Some(true)
            || rect.width <= 0.0
            || rect.height <= 0.0
        {
            return Err(format!(
                "`{selector}` exists but is not visible (no size on screen, or hidden by CSS), \
                 so there is nothing to capture."
            ));
        }
        Ok(rect)
    }

    /// Capture the WHOLE document, not just the viewport.
    ///
    /// Goes through `Page.captureScreenshot` with `captureBeyondViewport`,
    /// which renders the page at its full scroll height into one image — the
    /// one thing `CapturePreview` cannot do, since it photographs the surface
    /// as it is. Height is capped so a long feed does not produce a picture
    /// that downscales into an unreadable strip; the cap is reported so the
    /// caller knows the picture ends before the page does.
    ///
    /// DevTools-only. Off Windows, or if the browser refuses the method, the
    /// error names the alternative (scroll and capture the viewport).
    async fn screenshot_full_page(&self, label: &str) -> Result<BrowserResult, String> {
        use base64::Engine;
        const MAX_FULL_PAGE_HEIGHT: f64 = 6_000.0;

        if !self.devtools_available() {
            return Err(
                "a full-page capture needs the DevTools channel, which exists on Windows \
                        only. Scroll with browser_scroll and capture the viewport instead."
                    .into(),
            );
        }
        // Scroll through the page first, one screen at a time, then come back.
        //
        // A full-page capture renders everything below the fold WITHOUT ever
        // scrolling there, so sections that appear on scroll (reveal
        // animations, lazy images, IntersectionObserver content — most modern
        // landing pages) are photographed in their hidden "before" state: blank
        // bands the model then reported as a broken page. Walking the page
        // fires those triggers; the pause at the end lets the reveal
        // transitions finish before the frame is taken.
        let reveal_script = format!(
            "(async () => {{ \
                const se = document.scrollingElement || document.documentElement; \
                const startX = window.scrollX, startY = window.scrollY; \
                const step = Math.max(200, Math.floor(window.innerHeight * 0.8)); \
                const limit = Math.min(se.scrollHeight, {max}); \
                const pause = (ms) => new Promise((r) => setTimeout(r, ms)); \
                for (let y = 0; y < limit; y += step) {{ \
                    window.scrollTo({{ top: y, left: 0, behavior: 'instant' }}); \
                    await pause(120); \
                }} \
                window.scrollTo({{ top: limit, left: 0, behavior: 'instant' }}); \
                await pause(120); \
                window.scrollTo({{ top: startY, left: startX, behavior: 'instant' }}); \
                await pause(700); \
                return true; \
            }})()",
            max = MAX_FULL_PAGE_HEIGHT
        );
        let revealed = self.devtools_evaluate(label, &reveal_script, 15_000).await;
        if let Err(err) = &revealed {
            crate::logging::log_warn(
                "browser.screenshot",
                &format!("'{label}' full-page scroll-through failed, capturing anyway: {err}"),
            );
        }
        let metrics = self
            .devtools_evaluate(
                label,
                "({ width: Math.max(document.documentElement.scrollWidth, window.innerWidth), \
                    height: Math.max(document.documentElement.scrollHeight, window.innerHeight) })",
                5_000,
            )
            .await?;
        let width = metrics.get("width").and_then(Value::as_f64).unwrap_or(0.0);
        let height = metrics.get("height").and_then(Value::as_f64).unwrap_or(0.0);
        if width <= 0.0 || height <= 0.0 {
            return Err("the page reported no size, so there is nothing to capture".into());
        }
        let capped = height.min(MAX_FULL_PAGE_HEIGHT);

        let response = self
            .call_devtools(
                label,
                "Page.captureScreenshot",
                json!({
                    "format": "png",
                    "captureBeyondViewport": true,
                    "clip": { "x": 0, "y": 0, "width": width, "height": capped, "scale": 1 },
                }),
            )
            .await
            .map_err(|err| {
                format!(
                    "the browser refused a full-page capture ({err}). Scroll with browser_scroll \
                     and capture the viewport instead."
                )
            })?;
        let data = response
            .get("data")
            .and_then(Value::as_str)
            .ok_or_else(|| "the browser returned no image data for the full page".to_string())?;
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(data)
            .map_err(|err| format!("the full-page capture was not valid base64: {err}"))?;
        let mut result = finalize_screenshot(bytes, "native-full-page");
        if let Some(value) = result.value.as_mut().and_then(Value::as_object_mut) {
            value.insert("pageHeight".into(), json!(height.round()));
            // Said on every full-page capture: the page was scrolled through
            // first, but some content only renders WHILE it is on screen, and a
            // blank band here is not evidence of a broken page.
            let mut note = String::from(
                "A full-page capture renders parts of the page that are not on screen. The page \
                 was scrolled through first so scroll-triggered sections could appear, but \
                 content that only renders while visible can still show as a blank band. Before \
                 reporting missing content, scroll to it (browser_scroll) and capture the \
                 viewport.",
            );
            if revealed.is_err() {
                note.push_str(
                    " The scroll-through failed on this page, so blank bands are likely.",
                );
            }
            if height > capped {
                note.push_str(&format!(
                    " The page is {h}px tall; this capture stops at {c}px. Scroll and capture \
                     the viewport to see the rest.",
                    h = height.round(),
                    c = capped
                ));
            }
            value.insert("note".into(), json!(note));
        }
        Ok(result)
    }
}

/// Defensively clean a CSS selector that came from an LLM tool call.
///
/// Some providers (notably Deepseek-style chat-completion proxies)
/// occasionally leak a stop-sequence fragment such as `</` or a
/// half-emitted closing XML tag into the tail of a selector
/// argument — the model "thinks" it's about to close a `<parameter>`
/// block and the substring ends up inside the JSON value. Browsers
/// reject the malformed selector and the agent's `Screenshot Page`
/// step fails repeatedly.
///
/// CSS selectors never legitimately contain `<`, so we truncate at
/// the first `<` and trim surrounding whitespace. This is a
/// best-effort guardrail: if the model also stops mid-token the
/// selector still won't match, but it will at least produce a
/// well-formed `querySelector` error rather than a parser exception.
pub fn sanitize_selector(raw: &str) -> String {
    raw.split('<').next().unwrap_or("").trim().to_string()
}

/// Wire shape for results posted back from the page-side helper. The
/// `aurora_record_browser_result` Tauri command deserialises the
/// payload and forwards it to `BrowserManager::resolve_result`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BrowserResult {
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// Bound a capture for delivery: decode → fit inside the vision limit →
/// re-encode JPEG, base64 it for the model's picture block.
pub fn finalize_screenshot(bytes: Vec<u8>, capture_path: &str) -> BrowserResult {
    use base64::Engine;
    let (jpeg, width, height) = encode_screenshot(bytes);
    let base64 = base64::engine::general_purpose::STANDARD.encode(&jpeg);
    BrowserResult {
        ok: true,
        value: Some(json!({
            "base64": base64,
            "mediaType": "image/jpeg",
            "width": width,
            "height": height,
            "capturePath": capture_path,
        })),
        error: None,
    }
}

/// Persist a screenshot in `dir` (the conversation's `screenshots` folder) and
/// return its absolute path (loadable by the frontend via `convertFileSrc`).
/// Prunes stale files first so the folder can't grow without bound. The error
/// is the reason, for the tool to name; the screenshot itself still works
/// without the file (the card falls back to its caption).
///
/// Older threads reference `.png` files in the former app-wide
/// `<app_cache>/aurora-screenshots/`; those stay where they are and still draw.
pub fn save_screenshot(dir: &std::path::Path, bytes: &[u8]) -> Result<String, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("could not create {}: {e}", dir.display()))?;
    prune_old_screenshots(dir);
    // `.jpg` because that is what `encode_screenshot` writes.
    let file = dir.join(format!("shot-{}.jpg", Uuid::new_v4()));
    std::fs::write(&file, bytes).map_err(|e| format!("could not write {}: {e}", file.display()))?;
    Ok(file.to_string_lossy().to_string())
}

/// An element's box in viewport CSS pixels, and the viewport it was measured in.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ViewportRect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub viewport_width: f64,
    pub viewport_height: f64,
}

/// Cut `rect` out of a capture of the whole viewport.
///
/// The capture is in physical pixels and the rectangle in CSS pixels, and the
/// ratio between them is NOT simply `devicePixelRatio`: under a device-metrics
/// override the page reports the emulated ratio while the surface is painted
/// at the monitor's. So the scale is derived from the two things actually in
/// hand — the image's size and the viewport's — which is right in every case.
///
/// The rectangle is clipped to the viewport first. An element half off-screen
/// yields the visible half; one entirely off-screen is an error, because a
/// zero-size crop would come back as a blank picture that reads as "nothing
/// rendered".
pub(crate) fn crop_png_to_viewport_rect(png: &[u8], rect: &ViewportRect) -> Result<Vec<u8>, String> {
    let img = image::load_from_memory(png)
        .map_err(|err| format!("the native capture could not be decoded: {err}"))?;
    let (img_w, img_h) = (img.width() as f64, img.height() as f64);
    if rect.viewport_width <= 0.0 || rect.viewport_height <= 0.0 {
        return Err("the page reported a zero-size viewport".into());
    }
    let scale_x = img_w / rect.viewport_width;
    let scale_y = img_h / rect.viewport_height;

    let left = rect.x.max(0.0);
    let top = rect.y.max(0.0);
    let right = (rect.x + rect.width).min(rect.viewport_width);
    let bottom = (rect.y + rect.height).min(rect.viewport_height);
    if right - left < 1.0 || bottom - top < 1.0 {
        return Err(
            "the element is entirely outside the viewport, so a crop would be empty. Scroll it \
             into view (browser_scroll with its selector) and capture again."
                .into(),
        );
    }

    let x = (left * scale_x).floor().clamp(0.0, img_w - 1.0) as u32;
    let y = (top * scale_y).floor().clamp(0.0, img_h - 1.0) as u32;
    let w = ((right - left) * scale_x).ceil().max(1.0) as u32;
    let h = ((bottom - top) * scale_y).ceil().max(1.0) as u32;
    let w = w.min(img.width() - x);
    let h = h.min(img.height() - y);

    let cropped = image::imageops::crop_imm(&img, x, y, w, h).to_image();
    let mut out = Vec::new();
    image::DynamicImage::ImageRgba8(cropped)
        .write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
        .map_err(|err| format!("the cropped capture could not be encoded: {err}"))?;
    Ok(out)
}

/// One sentence from a `Runtime.evaluate` `exceptionDetails` object.
///
/// The browser's own account of a throw carries the message, and — when the
/// script threw rather than failed to parse — the line and column it happened
/// at. Both are kept: "ReferenceError: foo is not defined (line 3, column 12)"
/// tells the caller where to look; the bridge's `String(err)` only ever said
/// the first half.
pub(crate) fn describe_exception(details: &Value) -> String {
    let exception = details.get("exception");
    let message = exception
        .and_then(|e| e.get("description"))
        .and_then(Value::as_str)
        .map(|d| d.lines().next().unwrap_or(d).to_string())
        .or_else(|| {
            details
                .get("text")
                .and_then(Value::as_str)
                .map(str::to_string)
        })
        .unwrap_or_else(|| "the script threw".into());
    let line = details.get("lineNumber").and_then(Value::as_u64);
    let column = details.get("columnNumber").and_then(Value::as_u64);
    match (line, column) {
        // CDP numbers are zero-based; people count from one.
        (Some(l), Some(c)) => format!("{message} (line {}, column {})", l + 1, c + 1),
        _ => message,
    }
}

/// Prepare a capture for the model: decode, bound the longest edge, re-encode
/// as JPEG. Returns `(jpeg_bytes, width, height)`.
///
/// The rules live in [`crate::api::aurora_image::encode_for_vision`], shared
/// with `file_read`'s image path so a screenshot and an opened PNG reach the
/// model at the same size and quality — one definition of "how big an image
/// Aurora sends", not two that drift.
pub(crate) fn encode_screenshot(bytes: Vec<u8>) -> (Vec<u8>, u32, u32) {
    crate::api::aurora_image::encode_for_vision(bytes)
}

/// Keep only the newest [`SCREENSHOT_KEEP`] screenshot files, deleting the
/// oldest beyond that. Count-based (not age-based) so a reloaded thread can
/// still show its screenshots days later, while a burst of captures can't grow
/// the directory without bound. Best-effort, silent — errors are ignored.
fn prune_old_screenshots(dir: &std::path::Path) {
    const SCREENSHOT_KEEP: usize = 300;
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut files: Vec<(SystemTime, std::path::PathBuf)> = entries
        .flatten()
        .filter_map(|e| {
            let modified = e.metadata().ok()?.modified().ok()?;
            Some((modified, e.path()))
        })
        .collect();
    if files.len() <= SCREENSHOT_KEEP {
        return;
    }
    // Newest first, then drop everything past the keep count.
    files.sort_by(|a, b| b.0.cmp(&a.0));
    for (_, path) in files.into_iter().skip(SCREENSHOT_KEEP) {
        let _ = std::fs::remove_file(path);
    }
}

/// A device to show a page as. Built by the frontend from its presets
/// (`lib/browser/devices.ts`); every number is what the page will observe.
#[derive(Debug, Clone, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct DeviceSpec {
    /// Viewport width the page sees, in CSS pixels.
    pub width: f64,
    /// Viewport height the page sees, in CSS pixels.
    pub height: f64,
    /// `window.devicePixelRatio` the page sees.
    pub device_scale_factor: f64,
    /// Mobile layout + touch input.
    pub mobile: bool,
    /// The device browser's identity, so sites serve their mobile pages.
    pub user_agent: String,
    /// Painted pixels per CSS pixel: how far the device is shrunk to fit its
    /// frame in the panel. 1 = actual size.
    pub scale: f64,
    /// Which preset this is (`iphone`, `android`, `tablet`), so the agent's
    /// `browser_set_viewport {"device": …}` can tell its device from another
    /// one already showing. Empty from an older window.
    #[serde(default)]
    pub id: String,
}

impl DeviceSpec {
    pub(crate) fn validate(&self) -> Result<(), String> {
        let in_range = |v: f64, lo: f64, hi: f64| v.is_finite() && (lo..=hi).contains(&v);
        if !in_range(self.width, 1.0, 10_000.0) || !in_range(self.height, 1.0, 10_000.0) {
            return Err(format!(
                "device size {}x{} is outside 1-10000 CSS pixels",
                self.width, self.height
            ));
        }
        if !in_range(self.device_scale_factor, 0.5, 5.0) {
            return Err(format!(
                "device pixel ratio {} is outside 0.5-5",
                self.device_scale_factor
            ));
        }
        if !in_range(self.scale, 0.05, 2.0) {
            return Err(format!("fit scale {} is outside 0.05-2", self.scale));
        }
        Ok(())
    }
}

/// The scheme name registered in `lib.rs`.
pub const SCHEME: &str = "aurora-page";

/// The URL the panel should load instead of a `file://` one.
///
/// `None` when the input is not a `file://` URL, or on platforms where the
/// served origin would not receive the IPC bridge anyway.
#[must_use]
pub fn to_served_url(url: &str) -> Option<String> {
    if !cfg!(target_os = "windows") {
        return None;
    }
    let rest = url.strip_prefix("file://")?;
    // `file:///E:/x`, `file://localhost/E:/x` and the (wrong but seen)
    // `file://E:/x` all mean the same file.
    let path = rest
        .strip_prefix("localhost/")
        .or_else(|| rest.strip_prefix('/'))
        .unwrap_or(rest);
    Some(format!("http://{SCHEME}.localhost/{path}"))
}

/// The page-side helpers: console capture and `window.__aurora`. Added to every
/// page before its own scripts run.
pub const BROWSER_INIT_SCRIPT: &str = r#"
(function () {
  if (window.__aurora && window.__aurora.__bootstrapped) return;

  const ns = window.__aurora || (window.__aurora = {});
  ns.__bootstrapped = true;
  // Prefer the WEBVIEW's own label, not the window's. For an embedded in-tab
  // browser the webview is a child of the host window, so `currentWindow.label`
  // is the HOST ('agent-window') — which makes picked-element events carry the
  // wrong label and get filtered out by the panel. `currentWebview.label` is
  // the child's own label ('browser-agentwin'); it also equals the label for a
  // standalone browser window, so this is correct in both modes.
  ns.label = (window.__TAURI_INTERNALS__ && window.__TAURI_INTERNALS__.metadata && (
    (window.__TAURI_INTERNALS__.metadata.currentWebview && window.__TAURI_INTERNALS__.metadata.currentWebview.label) ||
    (window.__TAURI_INTERNALS__.metadata.currentWindow && window.__TAURI_INTERNALS__.metadata.currentWindow.label)
  )) || '';

  ns.invoke = function (cmd, args) {
    try {
      if (window.__TAURI_INTERNALS__ && window.__TAURI_INTERNALS__.invoke) {
        return window.__TAURI_INTERNALS__.invoke(cmd, args);
      }
    } catch (e) {
      console.warn('[aurora] invoke failed', e);
    }
    return Promise.resolve();
  };

  ns.cssPath = function (el) {
    if (!(el instanceof Element)) return '';
    const path = [];
    while (el && el.nodeType === Node.ELEMENT_NODE && path.length < 12) {
      let selector = el.nodeName.toLowerCase();
      if (el.id) {
        selector += '#' + CSS.escape(el.id);
        path.unshift(selector);
        break;
      }
      let sibling = el;
      let nth = 1;
      while ((sibling = sibling.previousElementSibling) != null) {
        if (sibling.nodeName.toLowerCase() === selector) nth++;
      }
      if (nth > 1) selector += ':nth-of-type(' + nth + ')';
      path.unshift(selector);
      el = el.parentElement;
    }
    return path.join(' > ');
  };

  // A one-line stand-in for an element: tag, id and the first classes, no
  // children. What a sibling or parent row in a pick looks like.
  ns.stub = function (el) {
    if (!(el instanceof Element)) return '';
    let s = '<' + el.tagName.toLowerCase();
    if (el.id) s += ' id="' + el.id + '"';
    const cls = typeof el.className === 'string' ? el.className.trim() : '';
    if (cls) s += ' class="' + (cls.length > 80 ? cls.slice(0, 80) + '…' : cls) + '"';
    return s + ' />';
  };

  // The ancestor chain the way a person reads it: `main.flex-1 >
  // section.hero > div.relative`, one class each, html/body left out. The
  // real selector (`cssPath`) is for querySelector; this one is for grepping
  // the source.
  ns.readablePath = function (el) {
    const parts = [];
    let cur = el instanceof Element ? el.parentElement : null;
    while (cur && cur !== document.body && cur !== document.documentElement && parts.length < 6) {
      let part = cur.tagName.toLowerCase();
      if (cur.id) part += '#' + cur.id;
      else {
        const cls = typeof cur.className === 'string' ? cur.className.trim().split(/\s+/)[0] : '';
        if (cls) part += '.' + cls;
      }
      parts.unshift(part);
      cur = cur.parentElement;
    }
    return parts.join(' > ');
  };

  // A fixed, short list of computed styles: enough to tell a 72px display
  // heading from a 14px label and how the box lays out, never a dump.
  ns.styleFacts = function (el) {
    const KEYS = ['display', 'position', 'flex-direction', 'justify-content', 'align-items',
      'gap', 'width', 'height', 'padding', 'margin', 'background-color', 'color',
      'font-size', 'font-weight', 'line-height', 'border-radius', 'border', 'opacity', 'z-index'];
    const out = [];
    try {
      const cs = getComputedStyle(el);
      for (const k of KEYS) {
        const v = cs.getPropertyValue(k);
        if (v && v !== 'normal' && v !== 'auto' && v !== 'none' && v !== '0px' && v !== 'rgba(0, 0, 0, 0)' && v !== '1') {
          out.push({ name: k, value: v });
        }
      }
    } catch (e) { /* detached node or a page that forbids it */ }
    return out;
  };

  // The component that owns the node, when a framework left a handle on it.
  // React keeps a fiber on the DOM node; walking `.return` finds the nearest
  // function or class component and its props. Vue 3 keeps the owning
  // instance on `__vueParentComponent`, Vue 2 on `__vue__`. Minified names
  // (`N9`) still say "a component owns this", which a bare div does not.
  ns.componentFacts = function (el) {
    const short = (v) => {
      if (v === null || v === undefined) return String(v);
      if (typeof v === 'function') return '[function]';
      if (typeof v === 'string') return v.length > 80 ? v.slice(0, 80) + '…' : v;
      if (typeof v !== 'object') return String(v);
      if (v && v.$$typeof) return '[element]';
      try { const s = JSON.stringify(v); return s.length > 80 ? s.slice(0, 80) + '…' : s; }
      catch (e) { return '[object]'; }
    };
    const propsOf = (obj) => {
      const out = [];
      if (!obj || typeof obj !== 'object') return out;
      for (const k of Object.keys(obj)) {
        if (k === 'children') continue;
        out.push({ name: k, value: short(obj[k]) });
        if (out.length >= 16) break;
      }
      return out;
    };
    try {
      const fiberKey = Object.keys(el).find((k) => k.startsWith('__reactFiber$'));
      if (fiberKey) {
        let f = el[fiberKey];
        let hops = 0;
        while (f && hops < 40) {
          const t = f.type;
          const named = typeof t === 'function' ? t : (t && typeof t === 'object' && (t.render || t.type)) ? (t.render || t.type) : null;
          if (named) {
            const name = named.displayName || named.name || (t && t.displayName) || '';
            if (name) return { framework: 'react', component: name, props: propsOf(f.memoizedProps) };
          }
          f = f.return;
          hops++;
        }
        return { framework: 'react', component: null, props: [] };
      }
      let cur = el;
      let hops = 0;
      while (cur && hops < 12) {
        const v3 = cur.__vueParentComponent;
        if (v3 && v3.type) {
          const name = v3.type.name || v3.type.__name || null;
          return { framework: 'vue', component: name, props: propsOf(v3.props) };
        }
        const v2 = cur.__vue__;
        if (v2 && v2.$options) {
          return { framework: 'vue', component: v2.$options.name || v2.$options._componentTag || null, props: propsOf(v2.$props) };
        }
        cur = cur.parentElement;
        hops++;
      }
    } catch (e) { /* a page that throws on key access */ }
    return null;
  };

  ns.describe = function (el, source) {
    if (!(el instanceof Element)) return null;
    const rect = el.getBoundingClientRect();
    const attrs = [];
    for (const attr of el.attributes) {
      attrs.push({ name: attr.name, value: attr.value });
      if (attrs.length >= 24) break;
    }
    let outer = el.outerHTML || '';
    if (outer.length > 4000) outer = outer.slice(0, 4000) + '... [truncated]';
    let text = (el.textContent || '').trim();
    if (text.length > 400) text = text.slice(0, 400) + '...';
    const parentEl = el.parentElement;
    const siblings = [];
    if (parentEl) {
      const kids = Array.from(parentEl.children);
      const at = kids.indexOf(el);
      // Up to five each side, the picked one marked, so the model sees the
      // row it sits in without another browser call.
      const from = Math.max(0, at - 5);
      const to = Math.min(kids.length, at + 6);
      for (let i = from; i < to; i++) {
        siblings.push((i === at ? '<!-- SELECTED --> ' : '') + ns.stub(kids[i]));
      }
    }
    const comp = ns.componentFacts(el);
    return {
      label: ns.label,
      selector: ns.cssPath(el),
      path: ns.readablePath(el),
      tagName: el.tagName.toLowerCase(),
      id: el.id || null,
      className: typeof el.className === 'string' ? el.className : null,
      text: text || null,
      outerHtml: outer,
      url: location.href,
      boundingRect: { x: rect.x, y: rect.y, width: rect.width, height: rect.height },
      attributes: attrs,
      styles: ns.styleFacts(el),
      parent: parentEl ? ns.stub(parentEl) : null,
      siblings: siblings,
      framework: comp ? comp.framework : null,
      component: comp ? comp.component : null,
      props: comp ? comp.props : null,
      source: source || 'inspector',
      note: null,
    };
  };

  ns.report = function (payload) {
    return ns.invoke('aurora_record_picked_element', { payload });
  };

  // ---- Two-way IPC --------------------------------------------------
  // The Rust side eval's expressions that end with
  // `__aurora.respond(requestId, { ok, value | error })`. We forward
  // the payload through `aurora_record_browser_result` so the
  // BrowserManager can resolve its oneshot channel.
  ns.respond = function (requestId, payload) {
    try {
      const wrapped = Object.assign({ requestId }, payload || {});
      return ns.invoke('aurora_record_browser_result', { payload: wrapped });
    } catch (e) {
      console.warn('[aurora] respond failed', e);
    }
  };

  // ---- Console buffer ----------------------------------------------
  // Rolling capture of console.* calls so `browser_get_console_logs`
  // can return what the agent is debugging without needing to keep a
  // devtools panel open. Cap is small enough not to leak memory.
  if (!ns.__logs) {
    ns.__logs = [];
    const MAX = 500;
    const stringify = (arg) => {
      if (arg === null || arg === undefined) return String(arg);
      if (typeof arg === 'string') return arg;
      // Errors FIRST. `JSON.stringify(new Error('boom'))` is '{}' — its own
      // properties are non-enumerable — so the single most common way to log
      // a failure (`console.error(err)`) used to record an empty object and
      // throw the message and stack away. That is the one log line anyone
      // actually needs.
      if (arg instanceof Error) {
        const head = (arg.name || 'Error') + ': ' + (arg.message || '');
        const stack = typeof arg.stack === 'string'
          ? arg.stack.split('\n').slice(1, 4).map((l) => l.trim()).join(' <- ')
          : '';
        return stack ? head + ' | ' + stack : head;
      }
      if (typeof arg === 'function') return '[function ' + (arg.name || 'anonymous') + ']';
      if (typeof arg === 'symbol' || typeof arg === 'bigint') return String(arg);
      // A DOM node stringifies to '{}' as well.
      if (typeof Node !== 'undefined' && arg instanceof Node) {
        const el = arg;
        return '<' + (el.nodeName || 'node').toLowerCase()
          + (el.id ? '#' + el.id : '')
          + (el.className && typeof el.className === 'string'
              ? '.' + el.className.trim().split(/\s+/).join('.') : '')
          + '>';
      }
      try {
        const seen = new WeakSet();
        // A circular structure throws, which would fall through to
        // '[object Object]' and lose everything; the replacer keeps the rest.
        return JSON.stringify(arg, (_k, v) => {
          if (typeof v === 'object' && v !== null) {
            if (seen.has(v)) return '[circular]';
            seen.add(v);
          }
          return v;
        });
      } catch (_) { return String(arg); }
    };
    // ONE trim, used by every writer. The two error listeners below used to
    // push without trimming, so a page stuck in an error loop grew this array
    // without bound — a memory leak in the user's page, caused by our
    // debugging aid.
    const record = (level, message) => {
      try {
        ns.__logs.push({ ts: Date.now(), level, message });
        if (ns.__logs.length > MAX) ns.__logs.splice(0, ns.__logs.length - MAX);
      } catch (_) { /* never break the page */ }
    };
    const wrap = (level, original) => function (...args) {
      record(level, args.map(stringify).join(' '));
      return original.apply(console, args);
    };
    ['log', 'info', 'warn', 'error', 'debug', 'trace'].forEach((level) => {
      const fn = console[level];
      if (typeof fn === 'function') console[level] = wrap(level, fn);
    });
    // `console.assert` only speaks when the assertion FAILS, and it is the
    // one console method whose silence is the success case.
    if (typeof console.assert === 'function') {
      const originalAssert = console.assert;
      console.assert = function (condition, ...args) {
        if (!condition) record('error', '[assert] ' + args.map(stringify).join(' '));
        return originalAssert.apply(console, [condition, ...args]);
      };
    }
    window.addEventListener('error', (e) => {
      // Location and stack included: '[uncaught] undefined is not a function'
      // with no file or line is barely more useful than silence.
      const where = e.filename ? ' (' + e.filename + ':' + e.lineno + ':' + e.colno + ')' : '';
      const detail = e.error instanceof Error ? stringify(e.error) : (e.message || String(e));
      record('error', '[uncaught] ' + detail + where);
    });
    window.addEventListener('unhandledrejection', (e) => {
      record('error', '[unhandled-rejection] ' + stringify(e.reason));
    });
  }

  // ---- DOM change counter ------------------------------------------
  // "Did my click do anything" cannot be answered from URL, title and page
  // height alone. A label swapping to 'Dark detected', a button's pressed
  // state flipping, and an absolutely-positioned overlay mounting all leave
  // those three identical — so the action reported that nothing changed about
  // a page that had visibly changed, which is worse than reporting nothing.
  //
  // A counter is O(1) to read. The alternative, serialising the whole DOM
  // twice per action to compare it, is not.
  if (!ns.__mutations) {
    ns.__mutations = { count: 0, last: 0 };
    try {
      const observer = new MutationObserver(function (records) {
        ns.__mutations.count += records.length;
        ns.__mutations.last = Date.now();
      });
      const observe = function () {
        if (!document.documentElement) return;
        observer.observe(document.documentElement, {
          subtree: true, childList: true, attributes: true, characterData: true,
        });
      };
      // The init script runs before the first paint, so on most loads there is
      // no documentElement to observe yet.
      if (document.documentElement) observe();
      else document.addEventListener('DOMContentLoaded', observe, { once: true });
    } catch (e) { /* never break the page over a debugging aid */ }
  }

  ns.getLogs = function (level, sinceMs) {
    let logs = ns.__logs.slice();
    if (level) logs = logs.filter((l) => l.level === level);
    if (typeof sinceMs === 'number') {
      const cutoff = Date.now() - sinceMs;
      logs = logs.filter((l) => l.ts >= cutoff);
    }
    return logs;
  };
})();
"#;
