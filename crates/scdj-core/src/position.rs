//! Fractional index keys for ordering things the user arranges by hand (the tracks of a
//! crate, P4.7): a key can always be made between two others without touching them, so a
//! move changes one row. A port of the well-known `fractional-indexing` algorithm
//! (base 62, integer part `a0`, `a1`, … so repeated appends stay short). Keys compare
//! correctly as plain strings (SQLite's default BINARY collation, ASCII order).

use crate::error::{Error, Result};

const DIGITS: &[u8; 62] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";
const ZERO: u8 = b'0';
const SMALLEST_INTEGER: &str = "A00000000000000000000000000";

fn invalid(message: impl Into<String>) -> Error {
    Error::Invalid(message.into())
}

fn digit_index(byte: u8) -> usize {
    DIGITS.iter().position(|d| *d == byte).unwrap_or(0)
}

/// A key between `a` and `b` (digits only, `a < b`, neither ends in a zero); `a` may be
/// empty, `b` of `None` means no upper bound.
fn midpoint(a: &[u8], b: Option<&[u8]>) -> Result<Vec<u8>> {
    if let Some(b) = b
        && a >= b
    {
        return Err(invalid(format!("{a:?} is not before {b:?}")));
    }
    if a.last() == Some(&ZERO) || b.is_some_and(|b| b.last() == Some(&ZERO)) {
        return Err(invalid("a position ends in a zero"));
    }
    if let Some(b) = b {
        // Common prefix (a counts as padded with zeros).
        let mut n = 0;
        while a.get(n).copied().unwrap_or(ZERO) == b.get(n).copied().unwrap_or(0) {
            n += 1;
        }
        if n > 0 {
            let mut out = b[..n].to_vec();
            out.extend(midpoint(&a[n.min(a.len())..], Some(&b[n..]))?);
            return Ok(out);
        }
    }
    let digit_a = a.first().map_or(0, |d| digit_index(*d));
    let digit_b = b
        .and_then(|b| b.first())
        .map_or(DIGITS.len(), |d| digit_index(*d));
    if digit_b - digit_a > 1 {
        let mid = (digit_a + digit_b).div_ceil(2);
        return Ok(vec![DIGITS[mid]]);
    }
    if let Some(b) = b
        && b.len() > 1
    {
        return Ok(b[..1].to_vec());
    }
    let mut out = vec![DIGITS[digit_a]];
    out.extend(midpoint(a.get(1..).unwrap_or(&[]), None)?);
    Ok(out)
}

fn integer_length(head: u8) -> Result<usize> {
    match head {
        b'a'..=b'z' => Ok((head - b'a') as usize + 2),
        b'A'..=b'Z' => Ok((b'Z' - head) as usize + 2),
        _ => Err(invalid(format!("invalid position head {:?}", head as char))),
    }
}

fn integer_part(key: &str) -> Result<&str> {
    let head = *key
        .as_bytes()
        .first()
        .ok_or_else(|| invalid("empty position"))?;
    let len = integer_length(head)?;
    if len > key.len() {
        return Err(invalid(format!("invalid position {key:?}")));
    }
    Ok(&key[..len])
}

fn validate(key: &str) -> Result<()> {
    if !key.bytes().all(|b| DIGITS.contains(&b)) {
        return Err(invalid(format!("invalid position {key:?}")));
    }
    if key == SMALLEST_INTEGER {
        return Err(invalid(format!("invalid position {key:?}")));
    }
    let int = integer_part(key)?;
    if key.as_bytes()[int.len()..].last() == Some(&ZERO) {
        return Err(invalid(format!("invalid position {key:?}")));
    }
    Ok(())
}

fn increment_integer(x: &str) -> Option<String> {
    let mut digs: Vec<u8> = x.as_bytes()[1..].to_vec();
    let mut head = x.as_bytes()[0];
    let mut carry = true;
    for d in digs.iter_mut().rev() {
        let next = digit_index(*d) + 1;
        if next == DIGITS.len() {
            *d = ZERO;
        } else {
            *d = DIGITS[next];
            carry = false;
            break;
        }
    }
    if carry {
        if head == b'Z' {
            return Some("a0".to_string());
        }
        if head == b'z' {
            return None;
        }
        head += 1;
        if head > b'a' {
            digs.push(ZERO);
        } else {
            digs.pop();
        }
    }
    digs.insert(0, head);
    Some(String::from_utf8(digs).expect("ascii"))
}

fn decrement_integer(x: &str) -> Option<String> {
    let last = DIGITS[DIGITS.len() - 1];
    let mut digs: Vec<u8> = x.as_bytes()[1..].to_vec();
    let mut head = x.as_bytes()[0];
    let mut borrow = true;
    for d in digs.iter_mut().rev() {
        let i = digit_index(*d);
        if i == 0 {
            *d = last;
        } else {
            *d = DIGITS[i - 1];
            borrow = false;
            break;
        }
    }
    if borrow {
        if head == b'a' {
            return Some(format!("Z{}", last as char));
        }
        if head == b'A' {
            return None;
        }
        head -= 1;
        if head < b'Z' {
            digs.push(last);
        } else {
            digs.pop();
        }
    }
    digs.insert(0, head);
    Some(String::from_utf8(digs).expect("ascii"))
}

fn text(bytes: Vec<u8>) -> String {
    String::from_utf8(bytes).expect("ascii")
}

/// A key that sorts after `a` (when given) and before `b` (when given).
pub fn key_between(a: Option<&str>, b: Option<&str>) -> Result<String> {
    if let Some(a) = a {
        validate(a)?;
    }
    if let Some(b) = b {
        validate(b)?;
    }
    if let (Some(a), Some(b)) = (a, b)
        && a >= b
    {
        return Err(invalid(format!("{a:?} is not before {b:?}")));
    }
    match (a, b) {
        (None, None) => Ok("a0".to_string()),
        (None, Some(b)) => {
            let ib = integer_part(b)?;
            let fb = &b[ib.len()..];
            if ib == SMALLEST_INTEGER {
                return Ok(format!("{ib}{}", text(midpoint(b"", Some(fb.as_bytes()))?)));
            }
            if ib < b {
                return Ok(ib.to_string());
            }
            decrement_integer(ib).ok_or_else(|| invalid("cannot go below the first position"))
        }
        (Some(a), None) => {
            let ia = integer_part(a)?;
            let fa = &a[ia.len()..];
            match increment_integer(ia) {
                Some(i) => Ok(i),
                None => Ok(format!("{ia}{}", text(midpoint(fa.as_bytes(), None)?))),
            }
        }
        (Some(a), Some(b)) => {
            let ia = integer_part(a)?;
            let fa = &a[ia.len()..];
            let ib = integer_part(b)?;
            let fb = &b[ib.len()..];
            if ia == ib {
                return Ok(format!(
                    "{ia}{}",
                    text(midpoint(fa.as_bytes(), Some(fb.as_bytes()))?)
                ));
            }
            let i = increment_integer(ia)
                .ok_or_else(|| invalid("cannot go above the last position"))?;
            if i.as_str() < b {
                return Ok(i);
            }
            Ok(format!("{ia}{}", text(midpoint(fa.as_bytes(), None)?)))
        }
    }
}

/// `n` keys in increasing order, all after `a` and before `b`, spread evenly.
pub fn n_keys_between(a: Option<&str>, b: Option<&str>, n: usize) -> Result<Vec<String>> {
    match n {
        0 => Ok(Vec::new()),
        1 => Ok(vec![key_between(a, b)?]),
        _ if b.is_none() => {
            let mut c = key_between(a, b)?;
            let mut out = vec![c.clone()];
            for _ in 0..n - 1 {
                c = key_between(Some(&c), b)?;
                out.push(c.clone());
            }
            Ok(out)
        }
        _ if a.is_none() => {
            let mut c = key_between(a, b)?;
            let mut out = vec![c.clone()];
            for _ in 0..n - 1 {
                c = key_between(a, Some(&c))?;
                out.push(c.clone());
            }
            out.reverse();
            Ok(out)
        }
        _ => {
            let mid = n / 2;
            let c = key_between(a, b)?;
            let mut out = n_keys_between(a, Some(&c), mid)?;
            out.push(c.clone());
            out.extend(n_keys_between(Some(&c), b, n - mid - 1)?);
            Ok(out)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sorted(keys: &[String]) -> bool {
        keys.windows(2).all(|w| w[0] < w[1])
    }

    #[test]
    fn first_key_and_neighbours() {
        assert_eq!(key_between(None, None).unwrap(), "a0");
        assert_eq!(key_between(Some("a0"), None).unwrap(), "a1");
        assert_eq!(key_between(None, Some("a0")).unwrap(), "Zz");
        assert_eq!(key_between(Some("a0"), Some("a1")).unwrap(), "a0V");
        assert_eq!(key_between(Some("a0"), Some("a0V")).unwrap(), "a0G");
    }

    #[test]
    fn appending_keeps_keys_short_and_ordered() {
        let mut keys = Vec::new();
        let mut last: Option<String> = None;
        for _ in 0..10_000 {
            let key = key_between(last.as_deref(), None).unwrap();
            last = Some(key.clone());
            keys.push(key);
        }
        assert!(sorted(&keys));
        assert!(keys.iter().all(|k| k.len() < 6), "{}", keys.last().unwrap());
    }

    #[test]
    fn prepending_stays_ordered() {
        let mut first = key_between(None, None).unwrap();
        for _ in 0..500 {
            let key = key_between(None, Some(&first)).unwrap();
            assert!(key < first);
            first = key;
        }
    }

    #[test]
    fn inserting_repeatedly_between_two_neighbours() {
        let a = "a0".to_string();
        let mut b = "a1".to_string();
        for _ in 0..200 {
            let mid = key_between(Some(&a), Some(&b)).unwrap();
            assert!(a < mid && mid < b, "{a} {mid} {b}");
            b = mid;
        }
        let mut a2 = "a0".to_string();
        let b2 = "a1".to_string();
        for _ in 0..200 {
            let mid = key_between(Some(&a2), Some(&b2)).unwrap();
            assert!(a2 < mid && mid < b2);
            a2 = mid;
        }
    }

    #[test]
    fn many_keys_are_spread_between() {
        for (a, b) in [
            (None, None),
            (Some("a0"), None),
            (None, Some("a0")),
            (Some("a0"), Some("a1")),
            (Some("a0"), Some("a0V")),
        ] {
            let keys = n_keys_between(a, b, 25).unwrap();
            assert_eq!(keys.len(), 25);
            assert!(sorted(&keys), "{keys:?}");
            if let Some(a) = a {
                assert!(a < keys[0].as_str());
            }
            if let Some(b) = b {
                assert!(keys[24].as_str() < b);
            }
        }
        assert!(n_keys_between(None, None, 0).unwrap().is_empty());
    }

    #[test]
    fn invalid_input_is_refused() {
        assert!(key_between(Some("a1"), Some("a0")).is_err());
        assert!(key_between(Some("a1"), Some("a1")).is_err());
        assert!(key_between(Some("a10"), None).is_err());
        assert!(key_between(Some(""), None).is_err());
        assert!(key_between(Some("a"), None).is_err());
        assert!(key_between(Some("a-"), None).is_err());
        assert!(key_between(Some("!0"), None).is_err());
        assert!(key_between(Some(SMALLEST_INTEGER), None).is_err());
    }
}
