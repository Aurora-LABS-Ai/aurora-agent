//! Money and counts as the cards print them.

/// `1,234,567`.
pub fn grouped(n: i64) -> String {
    let digits = n.unsigned_abs().to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    if n < 0 {
        format!("-{out}")
    } else {
        out
    }
}

/// `$83.98`, `-$0.09`, `12.00 CNY`.
pub fn money(amount: f64, currency: &str) -> String {
    let cents = (amount.abs() * 100.0).round() as i64;
    let body = format!("{}.{:02}", grouped(cents / 100), cents % 100);
    let sign = if amount < 0.0 && cents > 0 { "-" } else { "" };
    match currency.to_ascii_uppercase().as_str() {
        "USD" => format!("{sign}${body}"),
        "EUR" => format!("{sign}€{body}"),
        "GBP" => format!("{sign}£{body}"),
        other => format!("{sign}{body} {other}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn money_and_counts() {
        assert_eq!(money(83.98, "usd"), "$83.98");
        assert_eq!(money(-0.09, "USD"), "-$0.09");
        assert_eq!(money(1234.5, "cny"), "1,234.50 CNY");
        assert_eq!(grouped(1_234_567), "1,234,567");
    }
}
