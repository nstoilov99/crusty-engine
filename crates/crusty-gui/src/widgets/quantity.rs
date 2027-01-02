//! Numbers, units and times as text: the same in a field, on a ruler, at a playhead, in a
//! tooltip and where a value is only read.

/// How many digits after the point a number with this unit has, at least and at most: one
/// quantity looks the same in a field, on a ruler and where it is only read. `None` for a unit
/// without a rule, and for none.
pub fn decimals_of(unit: &str) -> Option<(usize, usize)> {
    Some(match unit {
        "m" | "m/s" | "m/s\u{b2}" | "\u{b0}" | "\u{b0}/s" | "\u{d7}" => (1, 3),
        "s" => (3, 3),
        "ms" => (2, 2),
        "px" => (0, 1),
        _ => return None,
    })
}

/// A number with its unit, as a field shows them: `1.5 m`, `0.250 s`. For a ruler, a playhead,
/// a tooltip or a [`ReadSlot`](super::ReadSlot).
pub fn quantity(number: f32, unit: &str) -> String {
    let (least, most) = decimals_of(unit).unwrap_or((0, 3));
    with_unit_of(&format_number(number, least, most), unit)
}

/// The sign for "times", which stands before its number.
pub(super) const TIMES: &str = "\u{d7}";

/// A number with its unit, as [`quantity`] has them, for one that is a text already.
pub fn with_unit_of(number: &str, unit: &str) -> String {
    match unit {
        TIMES => format!("{TIMES}{number}"),
        unit => format!("{number}{}", unit_suffix(unit)),
    }
}

/// What stands after a number that has this unit.
pub fn unit_suffix(unit: &str) -> String {
    match unit {
        "" | "\u{b0}" | "%" => unit.into(),
        unit => format!(" {unit}"),
    }
}

/// The text of a number, as fields show it: rounded to `max_decimals`, and without zeros at
/// its end past the first `min_decimals`.
pub fn format_number(number: f32, min_decimals: usize, max_decimals: usize) -> String {
    let mut text = format!("{number:.max_decimals$}");
    if let Some(point) = text.find('.') {
        let used = text.trim_end_matches('0').len();
        // Without any decimals there is no point.
        let least = match min_decimals {
            0 => point,
            some => (point + 1 + some).min(text.len()),
        };
        let used = if used == point + 1 { point } else { used };
        text.truncate(used.max(least));
    }
    match text.strip_prefix('-') {
        Some(zero) if zero.chars().all(|c| matches!(c, '0' | '.')) => zero.to_string(),
        _ => text,
    }
}

/// A large number in groups of three, with a comma between them: `147,336`.
pub fn group_digits(number: u64) -> String {
    let digits = number.to_string();
    let mut grouped = String::with_capacity(digits.len() * 2);
    for (at, digit) in digits.char_indices() {
        if at > 0 && (digits.len() - at).is_multiple_of(3) {
            grouped.push(',');
        }
        grouped.push(digit);
    }
    grouped
}

/// The text of a number with a comma between each three digits before the point: `-1,000.5`.
/// What is no number stays as it is.
pub fn in_groups(number: &str) -> String {
    let (sign, digits) = match number.strip_prefix('-') {
        Some(digits) => ("-", digits),
        None => ("", number),
    };
    let end = digits.find('.').unwrap_or(digits.len());
    let (whole, rest) = digits.split_at(end);
    match whole.parse() {
        Ok(whole) if whole >= 1000 => format!("{sign}{}{rest}", group_digits(whole)),
        _ => number.into(),
    }
}

/// An hour of the day as a time: `9.5` is `09:30`.
pub fn clock_text(hour: f32) -> String {
    if !hour.is_finite() {
        return hour.to_string();
    }
    let minutes = (hour.max(0.0) * 60.0).round() as u32;
    format!("{:02}:{:02}", minutes / 60, minutes % 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_quantity_looks_the_same_everywhere() {
        for (number, unit, text) in [
            (100.0, "%", "100%"),
            (0.0, "m", "0.0 m"),
            (-6.0, "m", "-6.0 m"),
            (0.075, "m", "0.075 m"),
            (45.0, "\u{b0}", "45.0\u{b0}"),
            (0.25, "s", "0.250 s"),
            (4.0, "ms", "4.00 ms"),
            (12.0, "wires", "12 wires"),
            (0.5, "", "0.5"),
        ] {
            assert_eq!(quantity(number, unit), text);
        }
    }

    #[test]
    fn a_large_number_has_groups_of_three() {
        for (number, text) in [
            (0, "0"),
            (999, "999"),
            (1000, "1,000"),
            (147_336, "147,336"),
            (1_000_000, "1,000,000"),
        ] {
            assert_eq!(group_digits(number), text);
        }
    }
}
