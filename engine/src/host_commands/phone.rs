//! Settings → Agent → Phone control, served by name. Bodies in
//! [`crate::phone::commands`]; the window registers the same functions.

use serde_json::Value;

use super::{arg, done, CommandContext, CommandError};
use crate::phone::commands as phone;

pub const COMMANDS: &[&str] = &[
    "phone_setup_get",
    "phone_setup_save",
    "phone_panel_state",
    "phone_panel_start",
    "phone_panel_cancel_start",
    "phone_panel_restart",
    "phone_panel_stop",
    "phone_panel_touch",
    "phone_panel_button",
    "phone_panel_keyboard",
    "phone_panel_screenshot",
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
        "phone_setup_get" => done(phone::phone_setup_get().await),
        "phone_setup_save" => done(phone::phone_setup_save(get!("sdkPath"), get!("defaultPhone")).await),
        "phone_panel_state" => done(phone::phone_panel_state().await),
        "phone_panel_start" => done(phone::phone_panel_start(get!("avd"), get!("boot")).await),
        "phone_panel_cancel_start" => done(phone::phone_panel_cancel_start(get!("avd")).await),
        "phone_panel_restart" => done(phone::phone_panel_restart(get!("serial"), get!("boot")).await),
        "phone_panel_stop" => done(phone::phone_panel_stop(get!("serial")).await),
        "phone_panel_touch" => {
            done(phone::phone_panel_touch(get!("serial"), get!("phase"), get!("x"), get!("y")).await)
        }
        "phone_panel_button" => done(phone::phone_panel_button(get!("serial"), get!("name")).await),
        "phone_panel_keyboard" => {
            done(phone::phone_panel_keyboard(get!("serial"), get!("text"), get!("keys")).await)
        }
        "phone_panel_screenshot" => done(phone::phone_panel_screenshot(get!("serial")).await),
        _ => return None,
    })
}
