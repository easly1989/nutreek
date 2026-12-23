//! Local times as Go's `time.Date` reads them.

use jiff::{Timestamp, civil::DateTime, tz::TimeZone};

/// The instant of a local time. When the clocks change, Go takes a time that does not exist or
/// exists twice with the offset it finds at the instant guessed from the wall clock read as UTC;
/// that is neither the earlier nor the later one by rule, and differs from jiff's `to_zoned`.
pub fn instant(local: DateTime, zone: &TimeZone) -> Result<Timestamp, jiff::Error> {
    let guess = zone.to_offset(TimeZone::UTC.to_timestamp(local)?);
    zone.to_offset(guess.to_timestamp(local)?)
        .to_timestamp(local)
}
