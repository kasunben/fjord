//! Identifier formats used in vault metadata.

/// Returns `true` if `s` is a canonical ULID: 26 uppercase Crockford
/// base32 characters whose first character is at most `7`.
pub fn is_ulid(s: &str) -> bool {
    let bytes = s.as_bytes();
    bytes.len() == 26
        && bytes[0] <= b'7'
        && bytes.iter().all(|b| {
            matches!(b, b'0'..=b'9' | b'A'..=b'H' | b'J' | b'K' | b'M' | b'N' | b'P'..=b'T' | b'V'..=b'Z')
        })
}

/// Returns `true` if `s` is a valid device id: 4 to 16 lowercase ASCII
/// letters or digits.
pub fn is_device_id(s: &str) -> bool {
    (4..=16).contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
}

/// Returns `true` if `s` is a valid short name (clients, backups,
/// providers): 1 to 32 lowercase ASCII letters, digits, `-` or `_`,
/// starting with a letter or digit.
pub fn is_slug(s: &str) -> bool {
    let bytes = s.as_bytes();
    (1..=32).contains(&bytes.len())
        && (bytes[0].is_ascii_lowercase() || bytes[0].is_ascii_digit())
        && bytes
            .iter()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'-' || *b == b'_')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ulid() {
        assert!(is_ulid("01JDX5W6Q8T2Z3N4M5P6R7S8T9"));
        assert!(!is_ulid("01JDX5W6Q8T2Z3N4M5P6R7S8T")); // too short
        assert!(!is_ulid("81JDX5W6Q8T2Z3N4M5P6R7S8T9")); // overflow
        assert!(!is_ulid("01JDX5W6Q8T2Z3N4M5P6R7S8TI")); // I is excluded
        assert!(!is_ulid("01jdx5w6q8t2z3n4m5p6r7s8t9")); // not canonical
    }

    #[test]
    fn device_id() {
        assert!(is_device_id("k7f3"));
        assert!(!is_device_id("k7f"));
        assert!(!is_device_id("K7F3"));
    }

    #[test]
    fn slug() {
        assert!(is_slug("phone"));
        assert!(is_slug("web-clipper_2"));
        assert!(!is_slug("-phone"));
        assert!(!is_slug("Phone"));
        assert!(!is_slug(""));
    }
}
