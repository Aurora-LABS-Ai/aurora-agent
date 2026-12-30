//! Aurora's icons, and behind them the Kit's own, which its controls ask for.

use std::borrow::Cow;

use gpui_kit::{AssetSource, Result, SharedString};
use rust_embed::RustEmbed;

const PREFIX: &str = "aurora/";

#[derive(RustEmbed)]
#[folder = "assets/icons"]
struct Icons;

pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        match path.strip_prefix(PREFIX) {
            Some(file) => Ok(Icons::get(file).map(|found| found.data)),
            None => gpui_kit::assets::Assets.load(path),
        }
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut found = gpui_kit::assets::Assets.list(path)?;
        found.extend(
            Icons::iter()
                .map(|file| format!("{PREFIX}{file}"))
                .filter(|file| file.starts_with(path))
                .map(SharedString::from),
        );
        Ok(found)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Name;

    #[test]
    fn every_name_has_its_file_and_the_kit_keeps_its_own() {
        for name in Name::ALL {
            let data = Assets.load(name.path()).unwrap();
            let data = data.unwrap_or_else(|| panic!("no file for {name:?}"));
            assert!(data.starts_with(b"<svg"), "{name:?}");
        }
        assert!(Assets.load("icons/check.svg").unwrap().is_some());
    }
}
