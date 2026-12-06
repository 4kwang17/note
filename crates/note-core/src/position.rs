//! Fractional ordering keys: strings that sort byte-wise and always leave room between two
//! neighbours. A port of the `fractional-indexing` algorithm (base 62), so keys made by
//! other implementations of it sort the same way here.

use thiserror::Error;

const DIGITS: &[u8] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";
const ZERO: u8 = b'0';
/// The smallest integer part; keys may not be exactly this.
const SMALLEST_INTEGER: &str = "A00000000000000000000000000";

#[derive(Debug, Error, PartialEq, Eq)]
pub enum KeyError {
    #[error("invalid order key: {0}")]
    Invalid(String),
    #[error("order keys out of order: {0} >= {1}")]
    OutOfOrder(String, String),
    #[error("order key space exhausted")]
    Exhausted,
}

fn digit_index(c: u8) -> Option<usize> {
    DIGITS.iter().position(|&d| d == c)
}

fn integer_length(head: u8) -> Result<usize, KeyError> {
    match head {
        b'a'..=b'z' => Ok((head - b'a') as usize + 2),
        b'A'..=b'Z' => Ok((b'Z' - head) as usize + 2),
        _ => Err(KeyError::Invalid((head as char).to_string())),
    }
}

fn integer_part(key: &str) -> Result<&str, KeyError> {
    let head = *key.as_bytes().first().ok_or_else(|| KeyError::Invalid(key.into()))?;
    let len = integer_length(head)?;
    if len > key.len() {
        return Err(KeyError::Invalid(key.into()));
    }
    Ok(&key[..len])
}

fn validate(key: &str) -> Result<(), KeyError> {
    if key == SMALLEST_INTEGER {
        return Err(KeyError::Invalid(key.into()));
    }
    if !key.bytes().all(|b| digit_index(b).is_some()) {
        return Err(KeyError::Invalid(key.into()));
    }
    let int = integer_part(key)?;
    let frac = &key[int.len()..];
    if frac.as_bytes().last() == Some(&ZERO) {
        return Err(KeyError::Invalid(key.into()));
    }
    Ok(())
}

/// A digit string strictly between `a` and `b` (fractional parts, no trailing zeros).
fn midpoint(a: &str, b: Option<&str>) -> Result<String, KeyError> {
    if let Some(b) = b
        && a >= b
    {
        return Err(KeyError::OutOfOrder(a.into(), b.into()));
    }
    if a.as_bytes().last() == Some(&ZERO) || b.is_some_and(|b| b.as_bytes().last() == Some(&ZERO)) {
        return Err(KeyError::Invalid("trailing zero".into()));
    }
    if let Some(b) = b {
        // Strip the longest common prefix, padding `a` with zeros.
        let ab = a.as_bytes();
        let bb = b.as_bytes();
        let mut n = 0;
        while n < bb.len() && ab.get(n).copied().unwrap_or(ZERO) == bb[n] {
            n += 1;
        }
        if n > 0 {
            let rest_a = if n <= a.len() { &a[n..] } else { "" };
            return Ok(format!("{}{}", &b[..n], midpoint(rest_a, Some(&b[n..]))?));
        }
    }
    let digit_a = a.bytes().next().map(|c| digit_index(c).unwrap_or(0)).unwrap_or(0);
    let digit_b = match b {
        Some(b) => b.bytes().next().map(|c| digit_index(c).unwrap_or(DIGITS.len())).unwrap_or(DIGITS.len()),
        None => DIGITS.len(),
    };
    if digit_b - digit_a > 1 {
        let mid = (digit_a + digit_b).div_ceil(2);
        Ok((DIGITS[mid] as char).to_string())
    } else if let Some(b) = b
        && b.len() > 1
    {
        Ok(b[..1].to_string())
    } else {
        let rest = if a.is_empty() { "" } else { &a[1..] };
        Ok(format!("{}{}", DIGITS[digit_a] as char, midpoint(rest, None)?))
    }
}

fn increment_integer(x: &str) -> Result<Option<String>, KeyError> {
    let bytes = x.as_bytes();
    let head = bytes[0];
    let mut digs: Vec<u8> = bytes[1..].to_vec();
    let mut carry = true;
    for d in digs.iter_mut().rev() {
        if !carry {
            break;
        }
        let i = digit_index(*d).ok_or_else(|| KeyError::Invalid(x.into()))? + 1;
        if i == DIGITS.len() {
            *d = ZERO;
        } else {
            *d = DIGITS[i];
            carry = false;
        }
    }
    if carry {
        if head == b'Z' {
            return Ok(Some(format!("a{}", ZERO as char)));
        }
        if head == b'z' {
            return Ok(None);
        }
        let h = head + 1;
        if h > b'a' {
            digs.push(ZERO);
        } else {
            digs.pop();
        }
        let mut out = vec![h];
        out.extend(digs);
        return Ok(Some(String::from_utf8(out).expect("ascii")));
    }
    let mut out = vec![head];
    out.extend(digs);
    Ok(Some(String::from_utf8(out).expect("ascii")))
}

fn decrement_integer(x: &str) -> Result<Option<String>, KeyError> {
    let bytes = x.as_bytes();
    let head = bytes[0];
    let last = *DIGITS.last().expect("digits");
    let mut digs: Vec<u8> = bytes[1..].to_vec();
    let mut borrow = true;
    for d in digs.iter_mut().rev() {
        if !borrow {
            break;
        }
        let i = digit_index(*d).ok_or_else(|| KeyError::Invalid(x.into()))?;
        if i == 0 {
            *d = last;
        } else {
            *d = DIGITS[i - 1];
            borrow = false;
        }
    }
    if borrow {
        if head == b'a' {
            return Ok(Some(format!("Z{}", last as char)));
        }
        if head == b'A' {
            return Ok(None);
        }
        let h = head - 1;
        if h < b'Z' {
            digs.push(last);
        } else {
            digs.pop();
        }
        let mut out = vec![h];
        out.extend(digs);
        return Ok(Some(String::from_utf8(out).expect("ascii")));
    }
    let mut out = vec![head];
    out.extend(digs);
    Ok(Some(String::from_utf8(out).expect("ascii")))
}

/// A key strictly between `a` and `b`; `None` means "no bound" on that side.
pub fn key_between(a: Option<&str>, b: Option<&str>) -> Result<String, KeyError> {
    if let Some(a) = a {
        validate(a)?;
    }
    if let Some(b) = b {
        validate(b)?;
    }
    if let (Some(a), Some(b)) = (a, b)
        && a >= b
    {
        return Err(KeyError::OutOfOrder(a.into(), b.into()));
    }
    match (a, b) {
        (None, None) => Ok(format!("a{}", ZERO as char)),
        (None, Some(b)) => {
            let ib = integer_part(b)?;
            let fb = &b[ib.len()..];
            if ib == SMALLEST_INTEGER {
                return Ok(format!("{ib}{}", midpoint("", Some(fb))?));
            }
            if ib < b {
                return Ok(ib.to_string());
            }
            decrement_integer(ib)?.ok_or(KeyError::Exhausted)
        }
        (Some(a), None) => {
            let ia = integer_part(a)?;
            let fa = &a[ia.len()..];
            match increment_integer(ia)? {
                Some(i) => Ok(i),
                None => Ok(format!("{ia}{}", midpoint(fa, None)?)),
            }
        }
        (Some(a), Some(b)) => {
            let ia = integer_part(a)?;
            let fa = &a[ia.len()..];
            let ib = integer_part(b)?;
            let fb = &b[ib.len()..];
            if ia == ib {
                return Ok(format!("{ia}{}", midpoint(fa, Some(fb))?));
            }
            let i = increment_integer(ia)?.ok_or(KeyError::Exhausted)?;
            if i.as_str() < b {
                return Ok(i);
            }
            Ok(format!("{ia}{}", midpoint(fa, None)?))
        }
    }
}

/// Like [`key_between`], but never fails: invalid or out-of-order bounds (left by
/// concurrent edits or corrupt data) are relaxed until a key can be made.
pub fn key_between_lenient(a: Option<&str>, b: Option<&str>) -> String {
    let a = a.filter(|k| validate(k).is_ok());
    let b = b.filter(|k| validate(k).is_ok());
    if let Ok(k) = key_between(a, b) {
        return k;
    }
    // Out of order: keep the lower bound only.
    if let Ok(k) = key_between(a, None) {
        return k;
    }
    key_between(None, b).unwrap_or_else(|_| "a0".into())
}

/// `n` keys in increasing order between `a` and `b`.
pub fn keys_between(a: Option<&str>, b: Option<&str>, n: usize) -> Vec<String> {
    let mut out = Vec::with_capacity(n);
    let mut prev = a.map(str::to_owned);
    for _ in 0..n {
        let k = key_between_lenient(prev.as_deref(), b);
        prev = Some(k.clone());
        out.push(k);
    }
    out
}

/// How pages sort by name where nothing else orders them (a vault's files): numbers first, by
/// value ("2" before "10"), then Latin letters A–Z ignoring case, then Hangul, then Japanese
/// (kana, and Han), then other scripts; punctuation and spaces before all of them.
pub fn name_order(name: &str) -> Vec<(u8, usize, String)> {
    let mut out = Vec::new();
    let mut chars = name.chars().peekable();
    while let Some(c) = chars.next() {
        if c.is_ascii_digit() {
            let mut run = String::from(c);
            while let Some(d) = chars.next_if(char::is_ascii_digit) {
                run.push(d);
            }
            let digits = run.trim_start_matches('0');
            out.push((1, digits.len(), digits.to_owned()));
            continue;
        }
        let class = match c as u32 {
            _ if c.is_alphabetic() && (c as u32) < 0x0250 => 2,
            0x1100..=0x11FF | 0x3130..=0x318F | 0xA960..=0xA97F | 0xAC00..=0xD7AF | 0xD7B0..=0xD7FF => 3,
            0x3040..=0x30FF | 0x31F0..=0x31FF | 0xFF66..=0xFF9F | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF => 4,
            _ if c.is_alphanumeric() => 5,
            _ => 0,
        };
        out.push((class, 0, c.to_lowercase().collect()));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kb(a: Option<&str>, b: Option<&str>) -> String {
        key_between(a, b).unwrap()
    }

    #[test]
    fn matches_reference_implementation() {
        // Cases from the fractional-indexing test suite.
        assert_eq!(kb(None, None), "a0");
        assert_eq!(kb(None, Some("a0")), "Zz");
        assert_eq!(kb(None, Some("Zz")), "Zy");
        assert_eq!(kb(Some("a0"), None), "a1");
        assert_eq!(kb(Some("a1"), None), "a2");
        assert_eq!(kb(Some("a0"), Some("a1")), "a0V");
        assert_eq!(kb(Some("a1"), Some("a2")), "a1V");
        assert_eq!(kb(Some("a0V"), Some("a1")), "a0l");
        assert_eq!(kb(Some("Zz"), Some("a0")), "ZzV");
        assert_eq!(kb(Some("Zz"), Some("a1")), "a0");
        assert_eq!(kb(None, Some("Y00")), "Xzzz");
        assert_eq!(kb(Some("bzz"), None), "c000");
        assert_eq!(kb(Some("a0"), Some("a0V")), "a0G");
        assert_eq!(kb(Some("a0"), Some("a0G")), "a08");
        assert_eq!(kb(Some("b125"), Some("b129")), "b127");
        assert_eq!(kb(Some("a0"), Some("a1V")), "a1");
        assert_eq!(kb(Some("Zz"), Some("a01")), "a0");
        assert_eq!(kb(None, Some("a0V")), "a0");
        assert_eq!(kb(None, Some("b999")), "b99");
        assert_eq!(kb(Some("zzzzzzzzzzzzzzzzzzzzzzzzzzy"), None), "zzzzzzzzzzzzzzzzzzzzzzzzzzz");
        assert_eq!(kb(Some("zzzzzzzzzzzzzzzzzzzzzzzzzzz"), None), "zzzzzzzzzzzzzzzzzzzzzzzzzzzV");
    }

    #[test]
    fn rejects_bad_input() {
        assert!(key_between(None, Some("A00000000000000000000000000")).is_err());
        assert!(key_between(Some("a00"), None).is_err());
        assert!(key_between(Some("a0"), Some("a0")).is_err());
        assert!(key_between(Some("a1"), Some("a0")).is_err());
        assert!(key_between(Some("0"), None).is_err());
    }

    #[test]
    fn lenient_always_produces_a_key() {
        let k = key_between_lenient(Some("a1"), Some("a0"));
        assert!(k.as_str() > "a1");
        let k = key_between_lenient(Some("!!"), Some("a0"));
        assert!(k.as_str() < "a0");
    }

    #[test]
    fn repeated_insertion_stays_ordered() {
        let mut keys = vec![kb(None, None)];
        for _ in 0..100 {
            let k = kb(None, Some(&keys[0]));
            keys.insert(0, k);
        }
        for _ in 0..100 {
            let k = kb(Some(&keys[0]), Some(&keys[1]));
            keys.insert(1, k);
        }
        let mut sorted = keys.clone();
        sorted.sort();
        assert_eq!(sorted, keys);
        let many = keys_between(Some("a0"), Some("a1"), 50);
        assert!(many.windows(2).all(|w| w[0] < w[1]));
        assert!(many.first().unwrap().as_str() > "a0" && many.last().unwrap().as_str() < "a1");
    }

    #[test]
    fn names_sort_numbers_latin_hangul_japanese() {
        let mut names = vec!["日本語", "가챠게임", "Zeta", "10 Ten", "alpha", "2 Two", "ひらがな", "Beta", "치지직", "(note)"];
        names.sort_by_key(|n| name_order(n));
        assert_eq!(names, ["(note)", "2 Two", "10 Ten", "alpha", "Beta", "Zeta", "가챠게임", "치지직", "ひらがな", "日本語"]);
    }
}
