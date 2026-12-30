//! Numbers and times, written as today's two detail pages write them.
use time::{OffsetDateTime, UtcOffset};

/// One turn: `4s`, `2m 5s`, `1h 3m`.
pub fn turn(ms: f64) -> String {
    if ms <= 0. {
        return "0s".into();
    }
    let s = (ms / 1000.).round() as u64;
    match (s / 3600, s / 60 % 60, s % 60) {
        (0, 0, s) => format!("{s}s"),
        (0, m, 0) => format!("{m}m"),
        (0, m, s) => format!("{m}m {s}s"),
        (h, 0, _) => format!("{h}h"),
        (h, m, _) => format!("{h}h {m}m"),
    }
}

/// A project's totals, to the minute: `—`, `<1m`, `4h 2m`.
pub fn worked(ms: f64) -> String {
    if ms <= 0. {
        return "—".into();
    }
    let m = (ms / 60_000.).round() as u64;
    match (m, m / 60, m % 60) {
        (0, ..) => "<1m".into(),
        (_, 0, m) => format!("{m}m"),
        (_, h, 0) => format!("{h}h"),
        (_, h, m) => format!("{h}h {m}m"),
    }
}

/// `840`, `12.4k`, `128k`, `1.2M`.
pub fn tokens(n: u64) -> String {
    let k = n as f64 / 1000.;
    if n < 1000 {
        n.to_string()
    } else if k < 10. {
        format!("{k:.1}k")
    } else if k < 1000. {
        format!("{k:.0}k")
    } else {
        format!("{:.1}M", k / 1000.)
    }
}

pub fn cost(usd: f64) -> String {
    if usd <= 0. {
        "$0.00".into()
    } else if usd < 0.01 {
        "<$0.01".into()
    } else {
        format!("${usd:.2}")
    }
}

/// `12,480`.
pub fn count(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

pub fn plural(n: u64, noun: &str) -> String {
    format!("{} {noun}{}", count(n), if n == 1 { "" } else { "s" })
}

fn date(ms: i64) -> String {
    let local = UtcOffset::current_local_offset().unwrap_or(UtcOffset::UTC);
    let Ok(at) = OffsetDateTime::from_unix_timestamp(ms / 1000) else {
        return String::new();
    };
    let at = at.to_offset(local);
    let month = at.month().to_string();
    format!(
        "{} {}, {}",
        month.get(..3).unwrap_or(&month),
        at.day(),
        at.year()
    )
}

/// `just now`, `5m ago`, `3h ago`, `2d ago`, or a date.
pub fn ago(then: i64, now: i64) -> String {
    let diff = now - then;
    match diff {
        ..=59_999 => "just now".into(),
        60_000..=3_599_999 => format!("{}m ago", diff / 60_000),
        3_600_000..=86_399_999 => format!("{}h ago", diff / 3_600_000),
        _ if diff / 86_400_000 < 30 => format!("{}d ago", diff / 86_400_000),
        _ => date(then),
    }
}

/// A project row's day: `today`, `yesterday`, `4d ago`, or a date.
pub fn day(iso: &str, now: i64) -> String {
    let Ok(at) = OffsetDateTime::parse(iso, &time::format_description::well_known::Rfc3339) else {
        return String::new();
    };
    let then = (at.unix_timestamp_nanos() / 1_000_000) as i64;
    match (now - then).div_euclid(86_400_000) {
        ..=0 => "today".into(),
        1 => "yesterday".into(),
        days @ 2..=29 => format!("{days}d ago"),
        _ => date(then),
    }
}

pub fn now() -> i64 {
    (OffsetDateTime::now_utc().unix_timestamp_nanos() / 1_000_000) as i64
}

#[cfg(test)]
mod tests {
    use super::{ago, cost, count, day, tokens, turn, worked};

    #[test]
    fn figures_read_as_todays_pages() {
        assert_eq!(
            (turn(4_200.), turn(125_000.), turn(3_780_000.), turn(0.)),
            ("4s".into(), "2m 5s".into(), "1h 3m".into(), "0s".into())
        );
        assert_eq!(
            (worked(0.), worked(20_000.), worked(7_200_000.)),
            ("—".into(), "<1m".into(), "2h".into())
        );
        assert_eq!(
            (
                tokens(840),
                tokens(1_240),
                tokens(128_300),
                tokens(1_200_000)
            ),
            ("840".into(), "1.2k".into(), "128k".into(), "1.2M".into())
        );
        assert_eq!(
            (cost(0.004), cost(1.5), count(12_480)),
            ("<$0.01".into(), "$1.50".into(), "12,480".into())
        );
        assert_eq!(
            (ago(0, 30_000), ago(0, 7_200_000), ago(0, 3 * 86_400_000)),
            ("just now".into(), "2h ago".into(), "3d ago".into())
        );
        assert_eq!(day("1970-01-01T00:00:00Z", 90_000_000), "yesterday");
    }
}
