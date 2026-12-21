//! Python-compatible text for strings and floats.
//!
//! The Python prototype is the reference for observable behaviour (the AST dump and the way
//! `print` shows floats), so the Rust compiler must produce the same text. These helpers copy
//! Python's `repr()` rules.

/// Python's `repr()` of a string: single quotes unless the text has a `'` and no `"`.
pub fn repr_str(s: &str) -> String {
    let quote = if s.contains('\'') && !s.contains('"') {
        '"'
    } else {
        '\''
    };
    let mut out = String::with_capacity(s.len() + 2);
    out.push(quote);
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c == quote => {
                out.push('\\');
                out.push(c);
            }
            c if (c as u32) < 0x20
                || (c as u32) == 0x7f
                || ((c as u32) >= 0x80 && (c as u32) < 0xa0) =>
            {
                out.push_str(&format!("\\x{:02x}", c as u32));
            }
            c => out.push(c),
        }
    }
    out.push(quote);
    out
}

/// Python's `repr()` of a one-character string, for messages like "unexpected character '$'".
pub fn repr_char(c: char) -> String {
    repr_str(&c.to_string())
}

/// Python's `repr()` of a float: the shortest text that reads back as the same double, in fixed
/// notation for exponents from -4 to 15 and scientific (`1e-05`, `1.5e+16`) outside it.
pub fn repr_float(x: f64) -> String {
    if x.is_nan() {
        return "nan".to_string();
    }
    if x.is_infinite() {
        return if x < 0.0 { "-inf" } else { "inf" }.to_string();
    }
    let sign = if x.is_sign_negative() { "-" } else { "" };
    format!("{sign}{}", layout(&format!("{:e}", x.abs())))
}

/// The same for an `f32`, using the shortest digits that identify the *32-bit* value.
pub fn repr_f32(x: f32) -> String {
    if !x.is_finite() {
        return repr_float(f64::from(x));
    }
    // Rust's `{:e}` of an f32 is already the shortest text that reads back as the same f32. The
    // prototype then prints the repr of the double that text denotes; we do the same.
    let text = format!("{:e}", x.abs());
    let sign = if x.is_sign_negative() { "-" } else { "" };
    format!("{sign}{}", layout(&text))
}

/// Lay out Rust's scientific text (`1.2345e-5`, `5e0`) the way Python's `repr` does.
fn layout(sci: &str) -> String {
    let (mantissa, exp) = sci.split_once('e').unwrap_or((sci, "0"));
    let exp: i32 = exp.parse().unwrap_or(0);
    let digits: String = mantissa.chars().filter(|c| *c != '.').collect();
    let decpt = exp + 1; // the value is 0.DIGITS * 10^decpt
    let n = digits.len() as i32;
    if decpt <= -4 || decpt > 16 {
        let mut out = digits[..1].to_string();
        if n > 1 {
            out.push('.');
            out.push_str(&digits[1..]);
        }
        let e = decpt - 1;
        out.push_str(&format!("e{}{:02}", if e < 0 { '-' } else { '+' }, e.abs()));
        out
    } else if decpt <= 0 {
        format!("0.{}{digits}", "0".repeat((-decpt) as usize))
    } else if decpt >= n {
        format!("{digits}{}.0", "0".repeat((decpt - n) as usize))
    } else {
        format!(
            "{}.{}",
            &digits[..decpt as usize],
            &digits[decpt as usize..]
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strings_use_python_quoting() {
        assert_eq!(repr_str("abc"), "'abc'");
        assert_eq!(repr_str("it's"), "\"it's\"");
        assert_eq!(repr_str("a\"b'c"), "'a\"b\\'c'");
        assert_eq!(repr_str("a\\b\n\t"), "'a\\\\b\\n\\t'");
        assert_eq!(repr_str("\0"), "'\\x00'");
        assert_eq!(repr_char('$'), "'$'");
        assert_eq!(repr_char('\''), "\"'\"");
    }

    #[test]
    fn floats_use_python_layout() {
        for (x, want) in [
            (0.0, "0.0"),
            (-0.0, "-0.0"),
            (1.0, "1.0"),
            (0.1, "0.1"),
            (100.0, "100.0"),
            (1e15, "1000000000000000.0"),
            (1e16, "1e+16"),
            (1.5e300, "1.5e+300"),
            (0.0001, "0.0001"),
            (0.00001, "1e-05"),
            (1.2345e-7, "1.2345e-07"),
            (123456.789, "123456.789"),
            (5.589999999999999, "5.589999999999999"),
            (f64::INFINITY, "inf"),
            (f64::NEG_INFINITY, "-inf"),
            (f64::NAN, "nan"),
        ] {
            assert_eq!(repr_float(x), want, "{x:?}");
        }
    }

    #[test]
    fn f32_uses_the_shortest_32_bit_digits() {
        assert_eq!(repr_f32(0.1), "0.1");
        assert_eq!(repr_f32(1.0 / 3.0), "0.33333334");
        assert_eq!(repr_f32(16777216.0), "16777216.0");
        assert_eq!(repr_f32(3.0e10), "30000000000.0");
    }
}
