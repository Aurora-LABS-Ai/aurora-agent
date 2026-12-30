use super::*;

#[test]
fn todays_script_is_found_and_its_answer_read() {
    let body = script().expect("found");
    assert!(body.contains(r#"meta[name="theme-color"]"#) && body.trim_end().ends_with("})()"));
    assert_eq!(parse("rgb(12, 34, 56)"), Some([12, 34, 56])); // theme-exempt: a page's answer being read
    assert_eq!(parse("rgba(255, 0, 0, 0.5)"), Some([255, 0, 0])); // theme-exempt: a page's answer being read
    assert_eq!(parse("color(srgb 1 0 0)"), None);
}
