//! Settings → Lights, served by name. Bodies in [`crate::lights::commands`];
//! the window registers the same functions.

use serde_json::Value;

use super::{arg, done, CommandContext, CommandError};
use crate::lights::commands as lights;
use crate::lights::settings::{LightsSettings, MomentKind};

pub const COMMANDS: &[&str] = &[
    "lights_feature_get",
    "lights_feature_set",
    "lights_get",
    "lights_save_settings",
    "lights_scan",
    "lights_test",
    "lights_identify",
    "lights_signal",
];

/// Run `name` if it is one of these; `None` hands it on.
pub(super) async fn dispatch(
    _ctx: &CommandContext,
    name: &str,
    args: &Value,
) -> Option<Result<Value, CommandError>> {
    let n = name;
    macro_rules! get {
        ($key:literal) => {
            match arg(n, args, $key) {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            }
        };
    }
    Some(match name {
        "lights_feature_get" => done(lights::lights_feature_get().await),
        "lights_feature_set" => done(lights::lights_feature_set(get!("enabled")).await),
        "lights_get" => done(lights::lights_get().await),
        "lights_save_settings" => {
            let settings: LightsSettings = get!("settings");
            done(lights::lights_save_settings(settings).await)
        }
        "lights_scan" => done(lights::lights_scan().await),
        "lights_test" => {
            let moment: MomentKind = get!("moment");
            done(lights::lights_test(moment).await)
        }
        "lights_identify" => done(lights::lights_identify(get!("stripId")).await),
        "lights_signal" => done(
            lights::lights_signal(get!("recording"), get!("contextFraction"), get!("contextCleared")).await,
        ),
        _ => return None,
    })
}
