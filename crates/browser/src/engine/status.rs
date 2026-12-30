//! The colour a phone or tablet would give its status bar over this page:
//! the page script in `status-bar.ts`.
use super::Page;

const SOURCE: &str = include_str!("status-bar.ts");

/// The text of `STATUS_BAR_COLOR_SCRIPT`, which the page runs.
fn script() -> Result<&'static str, String> {
    SOURCE
        .split_once("STATUS_BAR_COLOR_SCRIPT = String.raw`")
        .and_then(|(_, rest)| rest.split_once("`;"))
        .map(|(body, _)| body)
        .ok_or_else(|| "the status bar's page script is not where it was".to_owned())
}

/// The script, its answer spelled `rgb(…)` by the page itself: a theme colour
/// may be written any way CSS allows.
fn expression() -> Result<String, String> {
    Ok(format!(
        "(() => {{ const said = {}; const probe = document.createElement('span'); probe.style.color = said; \
         if (!probe.style.color) return ''; document.documentElement.appendChild(probe); \
         const read = getComputedStyle(probe).color; probe.remove(); return read; }})()",
        script()?
    ))
}

/// `rgb(r, g, b)` or `rgba(…)`.
fn parse(color: &str) -> Option<[u8; 3]> {
    let (_, inside) = color.trim().strip_prefix("rgb")?.split_once('(')?;
    let mut parts = inside.split([',', ' ', '/', ')']).filter(|p| !p.is_empty()).map(|p| p.parse::<f32>());
    let mut next = || Some(parts.next()?.ok()?.clamp(0., 255.).round() as u8);
    Some([next()?, next()?, next()?])
}

impl Page {
    pub async fn status_color(&self) -> Result<[u8; 3], String> {
        let said = self.evaluate(&expression()?).await?;
        // Not a colour reads as white, a phone's default.
        Ok(said.as_str().and_then(parse).unwrap_or(crate::tab::tablet::UNREAD))
    }
}

#[cfg(test)]
mod tests;
