use super::*;

#[test]
fn todays_scripts_are_found_whole() {
    let on = activate("#123456", "#ffffff").expect("both scripts"); // theme-exempt: made-up colours to find again in the script
    assert!(on.contains("ns.describe = function (el, source)"));
    assert!(on.contains("const ACCENT = '#123456';") && on.contains("const ACCENT_FG = '#ffffff';"));
    assert!(on.trim_end().ends_with("})();"), "cut short");
    assert!(script(DESKTOP, "INSPECTOR_DEACTIVATE_SCRIPT").expect("off").contains("ns.__inspector.detach()"));
    assert!(script(DESKTOP, "NO_SUCH").is_err());
}
