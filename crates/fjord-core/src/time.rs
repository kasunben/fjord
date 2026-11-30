//! RFC 3339 timestamps used in note metadata.
//!
//! `fjord-core` never reads the clock; callers pass Unix time in.

use alloc::{format, string::String};
use core::fmt;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// A validated RFC 3339 date-time, e.g. `2026-11-30T19:00:00Z`.
///
/// Parsing accepts fractional seconds and numeric offsets and keeps the text
/// exactly as written. Fjord itself writes whole seconds in UTC.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Timestamp(String);

/// Why a timestamp was rejected.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TimestampError(pub String);

impl fmt::Display for TimestampError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "`{}` is not an RFC 3339 date-time like 2026-11-30T19:00:00Z",
            self.0
        )
    }
}

impl core::error::Error for TimestampError {}

impl Timestamp {
    /// Validate and wrap an RFC 3339 date-time.
    pub fn parse(text: &str) -> Result<Self, TimestampError> {
        if is_rfc3339(text) {
            Ok(Self(text.into()))
        } else {
            Err(TimestampError(text.into()))
        }
    }

    /// Format Unix seconds as `YYYY-MM-DDTHH:MM:SSZ`.
    pub fn from_unix_seconds(secs: u64) -> Self {
        let days = secs / 86_400;
        let rem = secs % 86_400;
        let (year, month, day) = civil_from_days(days);
        Self(format!(
            "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
            rem / 3600,
            rem % 3600 / 60,
            rem % 60
        ))
    }

    /// The timestamp text.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Seconds since 1970-01-01T00:00:00Z, with the offset applied and any
    /// fraction dropped. Use this to compare times; the text may carry
    /// different offsets.
    pub fn unix_seconds(&self) -> i64 {
        // The text was validated when it was parsed.
        let b = self.0.as_bytes();
        let n = |from: usize, to: usize| i64::from(digits(&b[from..to]).unwrap_or(0));
        let days = days_from_civil(n(0, 4), n(5, 7), n(8, 10));
        let local = days * 86_400 + n(11, 13) * 3600 + n(14, 16) * 60 + n(17, 19);
        let len = b.len();
        let offset = match b.get(len - 6) {
            Some(sign @ (b'+' | b'-')) => {
                let seconds = n(len - 5, len - 3) * 3600 + n(len - 2, len) * 60;
                if *sign == b'+' { seconds } else { -seconds }
            }
            _ => 0,
        };
        local - offset
    }
}

impl fmt::Display for Timestamp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl Serialize for Timestamp {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for Timestamp {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        Timestamp::parse(&text).map_err(serde::de::Error::custom)
    }
}

/// Days since 1970-01-01 to (year, month, day), proleptic Gregorian.
fn civil_from_days(days: u64) -> (u64, u64, u64) {
    let z = days + 719_468;
    let era = z / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + u64::from(month <= 2);
    (year, month, day)
}

/// (year, month, day) to days since 1970-01-01, proleptic Gregorian.
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let yoe = year - era * 400;
    let mp = (month + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn is_leap(year: u32) -> bool {
    (year.is_multiple_of(4) && !year.is_multiple_of(100)) || year.is_multiple_of(400)
}

fn days_in_month(year: u32, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if is_leap(year) => 29,
        2 => 28,
        _ => 0,
    }
}

fn digits(bytes: &[u8]) -> Option<u32> {
    if bytes.is_empty() || !bytes.iter().all(u8::is_ascii_digit) {
        return None;
    }
    Some(
        bytes
            .iter()
            .fold(0, |acc, b| acc * 10 + u32::from(b - b'0')),
    )
}

fn is_rfc3339(text: &str) -> bool {
    let b = text.as_bytes();
    if b.len() < 20
        || b[4] != b'-'
        || b[7] != b'-'
        || !matches!(b[10], b'T' | b't')
        || b[13] != b':'
        || b[16] != b':'
    {
        return false;
    }
    let (Some(year), Some(month), Some(day), Some(hour), Some(minute), Some(second)) = (
        digits(&b[0..4]),
        digits(&b[5..7]),
        digits(&b[8..10]),
        digits(&b[11..13]),
        digits(&b[14..16]),
        digits(&b[17..19]),
    ) else {
        return false;
    };
    if !(1..=12).contains(&month)
        || day == 0
        || day > days_in_month(year, month)
        || hour > 23
        || minute > 59
        || second > 60
    {
        return false;
    }
    let mut rest = &b[19..];
    if let Some(after_dot) = rest.strip_prefix(b".") {
        let n = after_dot.iter().take_while(|c| c.is_ascii_digit()).count();
        if n == 0 {
            return false;
        }
        rest = &after_dot[n..];
    }
    match rest {
        [b'Z' | b'z'] => true,
        [b'+' | b'-', h1, h2, b':', m1, m2] => {
            matches!(
                (digits(&[*h1, *h2]), digits(&[*m1, *m2])),
                (Some(h), Some(m)) if h <= 23 && m <= 59
            )
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_unix_seconds() {
        assert_eq!(
            Timestamp::from_unix_seconds(0).as_str(),
            "1970-01-01T00:00:00Z"
        );
        assert_eq!(
            Timestamp::from_unix_seconds(951_782_400).as_str(),
            "2000-02-29T00:00:00Z"
        );
        assert_eq!(
            Timestamp::from_unix_seconds(1_796_065_200).as_str(),
            "2026-11-30T19:00:00Z"
        );
    }

    #[test]
    fn accepts_rfc3339() {
        for ok in [
            "2026-11-30T19:00:00Z",
            "2026-11-30t19:00:00z",
            "2026-11-30T19:00:00.123Z",
            "2026-11-30T20:00:00+01:00",
            "2024-02-29T00:00:00Z",
        ] {
            assert!(Timestamp::parse(ok).is_ok(), "{ok}");
        }
    }

    #[test]
    fn converts_to_unix_seconds() {
        for (text, secs) in [
            ("1970-01-01T00:00:00Z", 0),
            ("1969-12-31T23:59:59Z", -1),
            ("2000-02-29T00:00:00Z", 951_782_400),
            ("2026-11-30T19:00:00Z", 1_796_065_200),
            ("2026-11-30t19:00:00.999z", 1_796_065_200),
            ("2026-11-30T20:00:00+01:00", 1_796_065_200),
            ("2026-11-30T13:30:00-05:30", 1_796_065_200),
        ] {
            assert_eq!(
                Timestamp::parse(text).unwrap().unix_seconds(),
                secs,
                "{text}"
            );
        }
    }

    #[test]
    fn rejects_other_text() {
        for bad in [
            "",
            "2026-11-30",
            "2026-11-30 19:00:00Z",
            "2026-11-30T19:00:00",
            "2026-13-01T00:00:00Z",
            "2025-02-29T00:00:00Z",
            "2026-11-30T24:00:00Z",
            "2026-11-30T19:00:00.Z",
            "2026-11-30T19:00:00+1:00",
        ] {
            assert!(Timestamp::parse(bad).is_err(), "{bad}");
        }
    }
}
