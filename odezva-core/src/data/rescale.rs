//! Rewriting an expression so that it keeps its value when the project's
//! units change.
//!
//! A plain number is multiplied out. Anything else keeps its text: `$x`,
//! `$y`, `$z` and `$t` become `($z * r)`, in the old unit again, and the
//! whole is multiplied by the quantity's factor, `(…) * k`. Rewriting a
//! rewritten expression merges the factors instead of nesting them, so
//! switching units back and forth restores the text.

/// `source` with the value it has in the old units, written in the new
/// ones: `factor` is old unit / new unit of the field's quantity, `length`
/// and `time` are new unit / old unit of the variables.
pub fn rescale_source(source: &str, factor: f64, length: f64, time: f64) -> String {
    let trimmed = source.trim();
    if let Some(value) = literal(trimmed) {
        return number(value * factor);
    }
    let substituted = substitute(trimmed, length, time);
    let (inner, outer) = unwrap(&substituted);
    let factor = outer * factor;
    if is_one(factor) {
        inner.to_owned()
    } else {
        format!("({inner}) * {}", number(factor))
    }
}

/// `source` as a plain number. Rust also reads `inf` and `NaN`, which
/// here are parameters' names.
fn literal(source: &str) -> Option<f64> {
    let digits = source.trim_start_matches(['-', '+']);
    let starts = digits.starts_with(|c: char| c.is_ascii_digit() || c == '.');
    let value = source.parse::<f64>().ok()?;
    (starts && value.is_finite()).then_some(value)
}

/// `value` to 12 significant digits, as briefly as it reads back.
fn number(value: f64) -> String {
    let rounded: f64 = format!("{value:.11e}").parse().unwrap_or(value);
    format!("{rounded}")
}

fn is_one(value: f64) -> bool {
    (value - 1.0).abs() < 1e-12
}

/// `(inner) * k` as `(inner, k)`, when the parentheses enclose all of
/// `inner`; anything else as `(source, 1)`.
fn unwrap(source: &str) -> (&str, f64) {
    let Some((head, factor)) = source.rsplit_once(") * ") else {
        return (source, 1.0);
    };
    let (Some(inner), Ok(factor)) = (head.strip_prefix('('), factor.trim().parse::<f64>()) else {
        return (source, 1.0);
    };
    if encloses(inner) {
        (inner, factor)
    } else {
        (source, 1.0)
    }
}

/// Whether `inner`'s parentheses balance without closing below 0, so that
/// `(inner)` is one group.
fn encloses(inner: &str) -> bool {
    let mut depth = 0i32;
    for c in inner.chars() {
        match c {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth < 0 {
                    return false;
                }
            }
            _ => {}
        }
    }
    depth == 0
}

fn is_name(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Replaces the variables, merging with factors an earlier rescale wrote.
fn substitute(source: &str, length: f64, time: f64) -> String {
    let chars: Vec<char> = source.chars().collect();
    let mut out = String::with_capacity(source.len() + 16);
    let mut i = 0;
    while i < chars.len() {
        // An earlier `($v * k)`.
        if chars[i] == '('
            && let Some((variable, factor, end)) = scaled_variable(&chars[i..])
        {
            let ratio = if variable == 't' { time } else { length };
            out.push_str(&variable_text(variable, factor * ratio));
            i += end;
            continue;
        }
        if chars[i] == '$'
            && let Some(&variable) = chars.get(i + 1)
            && matches!(variable, 'x' | 'y' | 'z' | 't')
            && !chars.get(i + 2).is_some_and(|&c| is_name(c))
            && !(i > 0 && is_name(chars[i - 1]))
        {
            let ratio = if variable == 't' { time } else { length };
            out.push_str(&variable_text(variable, ratio));
            i += 2;
            continue;
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

fn variable_text(variable: char, factor: f64) -> String {
    if is_one(factor) {
        format!("${variable}")
    } else {
        format!("(${variable} * {})", number(factor))
    }
}

/// `($v * k)` at the start of `chars`: the variable, `k` and its length.
fn scaled_variable(chars: &[char]) -> Option<(char, f64, usize)> {
    let text: String = chars.iter().take(64).collect();
    let rest = text.strip_prefix("($")?;
    let variable = rest
        .chars()
        .next()
        .filter(|c| matches!(c, 'x' | 'y' | 'z' | 't'))?;
    let rest = rest[1..].strip_prefix(" * ")?;
    let close = rest.find(')')?;
    let factor = rest[..close].parse::<f64>().ok()?;
    let length = "($v * ".chars().count() + rest[..close].chars().count() + 1;
    Some((variable, factor, length))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_parameter_named_like_a_float_is_not_a_number() {
        assert_eq!(rescale_source("inf", 1000.0, 1.0, 1.0), "(inf) * 1000");
        assert_eq!(rescale_source("NaN", 1000.0, 1.0, 1.0), "(NaN) * 1000");
        assert_eq!(rescale_source("-2.5e3", 1000.0, 1.0, 1.0), "-2500000");
    }

    #[test]
    fn numbers_are_multiplied_out() {
        assert_eq!(rescale_source("2", 10.0, 1.0, 1.0), "20");
        assert_eq!(rescale_source(" 0.3 ", 0.1, 1.0, 1.0), "0.03");
        assert_eq!(rescale_source("1e9", 1e-9, 1.0, 1.0), "1");
    }

    #[test]
    fn expressions_are_wrapped_and_unwrapped() {
        let there = rescale_source("w + 2", 10.0, 1.0, 1.0);
        assert_eq!(there, "(w + 2) * 10");
        assert_eq!(rescale_source(&there, 0.1, 1.0, 1.0), "w + 2");
        // Parentheses that do not enclose all stay.
        assert_eq!(
            rescale_source("(a) * (b) * 2", 3.0, 1.0, 1.0),
            "((a) * (b) * 2) * 3"
        );
    }

    #[test]
    fn variables_are_kept_in_their_old_units() {
        let there = rescale_source("1 + $z / 10 + sin($t)", 1.0, 10.0, 1e3);
        assert_eq!(there, "1 + ($z * 10) / 10 + sin(($t * 1000))");
        assert_eq!(
            rescale_source(&there, 1.0, 0.1, 1e-3),
            "1 + $z / 10 + sin($t)"
        );
        // Names that only start like a variable are not one.
        assert_eq!(rescale_source("$zeta + a$z", 1.0, 2.0, 1.0), "$zeta + a$z");
    }
}
