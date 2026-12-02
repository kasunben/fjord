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

/// Crockford base32 alphabet (uppercase), used by ULIDs.
const CROCKFORD: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

/// Length of device ids created by [`device_id_from_random`].
pub const DEVICE_ID_LEN: usize = 6;

/// Build a canonical ULID from a millisecond Unix timestamp (only the low
/// 48 bits are used) and 80 bits of caller-supplied randomness.
///
/// `fjord-core` never reads clocks or random sources itself; callers pass
/// them in so the function stays pure and WASM-safe.
pub fn ulid_from_parts(unix_ms: u64, random: [u8; 10]) -> alloc::string::String {
    let mut value = u128::from(unix_ms & 0xFFFF_FFFF_FFFF) << 80;
    for (i, byte) in random.iter().enumerate() {
        value |= u128::from(*byte) << (72 - 8 * i);
    }
    (0..26)
        .map(|i| CROCKFORD[((value >> (125 - 5 * i)) & 31) as usize] as char)
        .collect()
}

/// Build a device id of [`DEVICE_ID_LEN`] lowercase Crockford base32
/// characters from caller-supplied random bytes.
pub fn device_id_from_random(random: [u8; DEVICE_ID_LEN]) -> alloc::string::String {
    random
        .iter()
        .map(|b| CROCKFORD[(b & 31) as usize].to_ascii_lowercase() as char)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ulid_generation() {
        let id = ulid_from_parts(0, [0; 10]);
        assert_eq!(id, "00000000000000000000000000");
        let id = ulid_from_parts(0xFFFF_FFFF_FFFF, [0xFF; 10]);
        assert_eq!(id, "7ZZZZZZZZZZZZZZZZZZZZZZZZZ");
        // Known vector: timestamp 1469918176385 (2016-07-30) encodes to 01ARYZ6S41.
        let id = ulid_from_parts(1_469_918_176_385, [0; 10]);
        assert!(id.starts_with("01ARYZ6S41"), "{id}");
        assert!(is_ulid(&ulid_from_parts(1_796_000_000_000, [7; 10])));
    }

    #[test]
    fn device_id_generation() {
        let id = device_id_from_random([0, 1, 31, 32, 200, 255]);
        assert_eq!(id, "01z08z");
        assert!(is_device_id(&id));
    }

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
