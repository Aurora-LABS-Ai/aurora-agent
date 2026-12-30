//! `live.test.ts` and `plot.test.ts`.

use std::collections::HashMap;

use crate::live::*;
use crate::plot::{curve_paths, frame, nearest_index, nice_ticks, Frame};

fn scope() -> HashMap<String, f64> {
    [
        ("p", 10000.0),
        ("rate", 7.0),
        ("years", 20.0),
        ("paid", 130000.0),
        ("total", 300850.92),
    ]
    .map(|(k, v)| (k.to_string(), v))
    .into()
}

fn fill(text: &str, closed: bool) -> (String, Vec<String>) {
    let mut problems = Vec::new();
    let out = fill_templates(text, &scope(), &mut problems, closed);
    (out, problems)
}

#[test]
fn reads_a_format() {
    let format = |unit, places, signed| Format {
        unit,
        places,
        signed,
    };
    assert_eq!(read_format("$"), format(Some("$"), None, false));
    assert_eq!(read_format(" 2 "), format(None, Some(2), false));
    assert_eq!(read_format("$ 0"), format(Some("$"), Some(0), false));
    assert_eq!(read_format("+$ 0"), format(Some("$"), Some(0), true));
    assert_eq!(read_format("year/years"), format(Some("year/years"), None, false));
    assert_eq!(read_format("m2"), format(Some("m2"), None, false));
    assert_eq!(read_format(""), format(None, None, false));
}

#[test]
fn prints_a_number_the_way_its_format_says() {
    for (value, format, text) in [
        (300850.92, "$ 0", "$300,851"),
        (300850.92, "$", "$300,850.92"),
        (170850.92, "+$ 0", "+$170,851"),
        (-12.5, "+$ 0", "−$13"),
        (56.789, "% 1", "56.8%"),
        (1.0, "year/years", "1 year"),
        (20.0, "year/years", "20 years"),
        (1250.456, "", "1,250.46"),
        (999999.999, "", "1,000,000"),
        (1.005, "", "1.01"),
        (1500.0, "g", "1.5 kg"),
        (95.0, "min", "1 h 35 min"),
    ] {
        assert_eq!(format_live(value, format), text, "{value} {format}");
    }
}

#[test]
fn fills_formulas_and_leaves_the_sentence_alone() {
    assert_eq!(fill("After {years} years: {total : $ 0}", true).0, "After 20 years: $300,851");
    assert_eq!(fill("Interest | {total - paid : +$ 0} [good]", true).0, "Interest | +$170,851 [good]");
    assert_eq!(fill("{p * (1 + rate / 100)}", true).0, "10,700");
    assert_eq!(fill("no braces here", true).0, "no braces here");
}

#[test]
fn leaves_braces_that_are_not_a_formula() {
    for text in [
        "JSON like {\"a\": 1} stays",
        "a set {a, b} stays",
        "empty {} stays",
        "unclosed {years stays",
    ] {
        assert_eq!(fill(text, true).0, text);
    }
    assert_eq!(fill("`{years}` in code, {years} outside", true).0, "`{years}` in code, 20 outside");
}

#[test]
fn names_a_formula_it_cannot_work_out() {
    let (text, problems) = fill("Each pays {total / guests : $}", true);
    assert_eq!(text, "Each pays ?");
    assert_eq!(problems, ["{total / guests : $} — nothing in this box is called \"guests\""]);
    let (text, problems) = fill("Each pays {total / guests : $}", false);
    assert_eq!(text, "Each pays …");
    assert!(problems.is_empty());
}

#[test]
fn works_a_formula_out_or_says_why_not() {
    let scope = scope();
    assert_eq!(evaluate_formula("p * 2", &scope), Ok(20000.0));
    assert_eq!(evaluate_formula("p / (years - 20)", &scope), Err("divides by zero".into()));
    assert_eq!(evaluate_formula("p * 2 kg", &scope), Err("\"kg\" is not part of a formula".into()));
    for (formula, value) in [
        ("2 ^ 3 ^ 2", 512.0),
        ("-2 ^ 2", -4.0),
        ("if(1 > 0, 5, 1 / 0)", 5.0),
        ("round(2.5) + max(1, 4, 2)", 7.0),
        ("clamp(12, 0, 10) + mod(-1, 5)", 14.0),
    ] {
        assert_eq!(evaluate_formula(formula, &scope), Ok(value), "{formula}");
    }
    assert!(evaluate_formula("constructor(1)", &scope).is_err());
}

#[test]
fn finds_the_number_in_a_field() {
    assert_eq!(read_number("130,000"), Some(130000.0));
    assert_eq!(read_number("$130,000.50"), Some(130000.5));
    assert_eq!(read_number("−12.5%"), Some(-12.5));
    assert_eq!(read_number("about 40 ms"), Some(40.0));
    assert_eq!(read_number("none"), None);
}

#[test]
fn samples_a_whole_axis_at_each_whole_number() {
    let curve = sample_curve("p + 1000 * x", 0.0, 20.0, &scope()).unwrap();
    assert!(curve.whole);
    assert_eq!((curve.stride, curve.points.len()), (6, 121));
    assert_eq!(curve.points[0], Point { x: 0.0, y: Some(10000.0) });
    assert_eq!(curve.points[120], Point { x: 20.0, y: Some(30000.0) });
    for year in 0..=20 {
        assert_eq!(curve.points[year * 6].x, year as f64);
    }
}

#[test]
fn leaves_a_gap_and_names_a_formula_with_no_value_anywhere() {
    let curve = sample_curve("1 / x", -2.0, 2.0, &scope()).unwrap();
    let at = |x: f64| curve.points.iter().find(|p| p.x == x).unwrap().y;
    assert_eq!((at(0.0), at(1.0)), (None, Some(1.0)));
    let smooth = sample_curve("sin(x)", 0.0, 6.28, &scope()).unwrap();
    assert!(!smooth.whole);
    assert_eq!(smooth.points.len(), 121);
    assert_eq!(
        sample_curve("x * missing", 0.0, 10.0, &scope()).unwrap_err(),
        "nothing in this box is called \"missing\""
    );
    assert_eq!(
        sample_curve("x +", 0.0, 10.0, &scope()).unwrap_err(),
        "the formula ends too early"
    );
}

fn curve(formula: &str, from: f64, to: f64) -> Vec<Point> {
    sample_curve(formula, from, to, &HashMap::new()).unwrap().points
}

fn framed(points: &[Point], marks: &[(f64, f64)], from: f64, to: f64, whole: bool) -> Frame {
    frame(&[points], marks, (from, to), whole)
}

#[test]
fn picks_round_ticks() {
    assert_eq!(nice_ticks(0.0, 320000.0, 4.0), [0.0, 100000.0, 200000.0, 300000.0]);
    assert_eq!(nice_ticks(-10.0, 10.0, 4.0), [-10.0, -5.0, 0.0, 5.0, 10.0]);
    assert_eq!(nice_ticks(0.0, 1.0, 4.0), [0.0, 0.5, 1.0]);
    assert_eq!(nice_ticks(0.0, 0.3, 3.0), [0.0, 0.1, 0.2, 0.3]);
    assert_eq!(nice_ticks(5.0, 5.0, 4.0), [5.0]);
}

#[test]
fn opens_the_range_to_round_numbers() {
    let growth = curve("10000 * 1.07 ^ x", 0.0, 20.0);
    let f = framed(&growth, &[], 0.0, 20.0, true);
    assert_eq!((f.y_min, f.y_max), (0.0, 40000.0));
    assert!(f.x_ticks.iter().all(|t| t.fract() == 0.0));
    assert_eq!((f.x_ticks.first(), f.x_ticks.last()), (Some(&0.0), Some(&20.0)));
}

#[test]
fn keeps_roots_in_view_follows_the_curve_not_its_pole_and_pads_a_flat_line() {
    let parabola = curve("x ^ 2 - 4", -6.0, 6.0);
    let f = framed(&parabola, &[(-2.0, 0.0), (2.0, 0.0)], -6.0, 6.0, true);
    assert!(f.y_min <= -4.0 && f.y_max >= 32.0);
    assert!(f.y_share(0.0) > 0.0 && f.y_share(0.0) < 1.0);
    assert!((f.x_share(0.0) - 0.5).abs() < 1e-9);
    let pole = curve("1 / (x - 0.013)", -5.0, 5.5);
    let f = framed(&pole, &[], -5.0, 5.5, false);
    assert!(f.y_max < 50.0 && f.y_min > -50.0);
    let flat = curve("5 + 0 * x", 0.0, 10.0);
    let f = framed(&flat, &[], 0.0, 10.0, true);
    assert!(f.y_min < 5.0 && f.y_max > 5.0);
}

#[test]
fn draws_paths_that_break_at_gaps() {
    let line = curve("x", 0.0, 10.0);
    let f = framed(&line, &[], 0.0, 10.0, true);
    let paths = curve_paths(&line, &f);
    assert_eq!(paths.len(), 1);
    assert_eq!(paths[0].first(), Some(&(0.0, 1.0)));
    assert_eq!(paths[0].last(), Some(&(1.0, 0.0)));
    let root = curve("sqrt(x)", -4.0, 4.0);
    let paths = curve_paths(&root, &framed(&root, &[], -4.0, 4.0, true));
    assert_eq!(paths.len(), 1);
    assert!((paths[0][0].0 - 0.5).abs() < 1e-9);
    let split = curve("1 / x", -2.0, 2.0);
    assert_eq!(curve_paths(&split, &framed(&split, &[], -2.0, 2.0, true)).len(), 2);
}

#[test]
fn finds_the_sample_under_the_pointer() {
    let line = curve("x", 0.0, 20.0);
    assert_eq!(line.len(), 121);
    assert_eq!(nearest_index(&line, 0.0), 0);
    assert_eq!(nearest_index(&line, 0.5), 60);
    assert_eq!(line[60].x, 10.0);
    assert_eq!(nearest_index(&line, 1.4), 120);
    assert_eq!(nearest_index(&[], 0.5), 0);
}
