//! The Fast switch of Cursor and Codex models (`lib/model/cursor-fast.ts`),
//! an engine preference holding the model rows that are on.

use std::collections::BTreeMap;

use serde_json::Value;

use crate::engine;
use crate::store::{Change, Models, State};
use crate::picker::PickerModel;
use crate::variants::{cursor_fast_available, split_cursor};

pub const FAST_KEY: &str = "agw:cursor-fast";

pub fn parse(text: &str) -> BTreeMap<String, bool> {
    let Ok(Value::Object(map)) = serde_json::from_str::<Value>(text) else { return BTreeMap::new() };
    map.into_iter().filter(|(_, v)| *v == Value::Bool(true)).map(|(k, _)| (k, true)).collect()
}

impl State {
    /// Whether the row offers a Fast switch.
    pub fn fast_offered(&self, row: &PickerModel) -> bool {
        match row.provider_id.as_str() {
            "codex" => true,
            "cursor" => cursor_fast_available(&row.model_key, row.reasoning.as_ref(), &self.cursor_ids),
            _ => false,
        }
    }

    pub fn fast_on(&self, row: &PickerModel) -> bool {
        self.fast_offered(row)
            && row.row_id.as_ref().is_some_and(|id| match self.fast.get(id) {
                Some(on) => *on,
                None => split_cursor(&row.model_key).fast,
            })
    }
}

impl Models {
    pub async fn set_fast(&self, row_id: &str, on: bool) -> Result<(), String> {
        let stored = engine::client_pref(&*self.host, FAST_KEY).await?;
        let mut map = stored.map(|t| parse(&t)).unwrap_or_default();
        if on {
            map.insert(row_id.to_string(), true);
        } else {
            map.remove(row_id);
        }
        let text = serde_json::to_string(&map).map_err(|e| e.to_string())?;
        engine::save_client_pref(&*self.host, FAST_KEY, &text).await?;
        self.update(Change::Selection, |s| s.fast = map);
        Ok(())
    }
}
