//! Clock and randomness for ids. `fjord-core` stays pure; this module
//! supplies the time and random bytes it needs.

use std::{
    io,
    time::{SystemTime, UNIX_EPOCH},
};

use fjord_core::id::{DEVICE_ID_LEN, device_id_from_random, ulid_from_parts};

/// The current Unix time in milliseconds.
pub fn now_ms() -> io::Result<u64> {
    let ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| io::Error::other("system clock is before 1970"))?
        .as_millis();
    Ok(u64::try_from(ms).unwrap_or(u64::MAX))
}

/// A new ULID for the given time.
pub fn new_ulid(unix_ms: u64) -> io::Result<String> {
    let mut random = [0u8; 10];
    fill(&mut random)?;
    Ok(ulid_from_parts(unix_ms, random))
}

/// A new random device id.
pub fn new_device_id() -> io::Result<String> {
    let mut random = [0u8; DEVICE_ID_LEN];
    fill(&mut random)?;
    Ok(device_id_from_random(random))
}

fn fill(bytes: &mut [u8]) -> io::Result<()> {
    getrandom::fill(bytes).map_err(|e| io::Error::other(format!("no random source: {e}")))
}
