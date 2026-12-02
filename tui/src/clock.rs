//! local wall-clock for line timestamps — libc's localtime on unix, utc elsewhere
//! (no date-time dependency for one `HH:MM`).

use std::time::{SystemTime, UNIX_EPOCH};

/// unix seconds now.
/// unix time in milliseconds.
pub(crate) fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

pub(crate) fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// (hour, minute) of a unix timestamp in local time.
#[cfg(unix)]
pub(crate) fn hhmm(secs: u64) -> (u32, u32) {
    // `as _`, not `libc::time_t`: that alias is deprecated on musl, and the cast is the same size either way
    let t = secs as _;
    // SAFETY: localtime_r writes only into the zeroed tm we hand it.
    let tm = unsafe {
        let mut tm: libc::tm = std::mem::zeroed();
        if libc::localtime_r(&t, &mut tm).is_null() {
            return utc_hhmm(secs);
        }
        tm
    };
    (tm.tm_hour as u32 % 24, tm.tm_min as u32 % 60)
}

#[cfg(not(unix))]
pub(crate) fn hhmm(secs: u64) -> (u32, u32) {
    utc_hhmm(secs)
}

/// the local month, 1-12.
#[cfg(unix)]
pub(crate) fn month_now() -> u32 {
    let secs = now_secs();
    let t = secs as _;
    // SAFETY: localtime_r writes only into the zeroed tm we hand it.
    let tm = unsafe {
        let mut tm: libc::tm = std::mem::zeroed();
        if libc::localtime_r(&t, &mut tm).is_null() {
            return utc_month(secs);
        }
        tm
    };
    (tm.tm_mon as u32 % 12) + 1
}

#[cfg(not(unix))]
pub(crate) fn month_now() -> u32 {
    utc_month(now_secs())
}

/// month 1-12 of a unix timestamp in utc.
fn utc_month(secs: u64) -> u32 {
    let z = (secs / 86400) as i64 + 719_468;
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    (if mp < 10 { mp + 3 } else { mp - 9 }) as u32
}

/// the clock as the site writes it (`timestampFormat`, client/utils/helpers.js formatClock): `14:05`,
/// or `2:05pm` for 12h. the 12h hour is padded to two columns so a column of them lines up: the
/// text is a fixed 5 columns (24h) or 7 (12h), never jittering with the hour.
pub(crate) fn label(h: u32, m: u32, twelve: bool) -> String {
    if twelve {
        let ampm = if h >= 12 { "pm" } else { "am" };
        let h12 = if h.is_multiple_of(12) { 12 } else { h % 12 };
        format!("{h12:>2}:{m:02}{ampm}")
    } else {
        format!("{h:02}:{m:02}")
    }
}

fn utc_hhmm(secs: u64) -> (u32, u32) {
    ((secs / 3600 % 24) as u32, (secs / 60 % 60) as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_clock_reads_as_the_site_writes_it() {
        // helpers.js formatClock: 24h `HH:MM`, 12h `h:mm` + am/pm, midnight and noon are 12
        assert_eq!(label(14, 5, false), "14:05");
        assert_eq!(label(0, 0, false), "00:00");
        assert_eq!(label(14, 5, true).trim(), "2:05pm");
        assert_eq!(label(0, 7, true).trim(), "12:07am");
        assert_eq!(label(12, 0, true).trim(), "12:00pm");
        assert_eq!(label(11, 59, true).trim(), "11:59am");
        // every hour is the same width, so a column of stamps never jitters
        assert!((0..24).all(|h| label(h, 9, true).len() == 7));
        assert!((0..24).all(|h| label(h, 9, false).len() == 5));
    }

    #[test]
    fn utc_fallback_reads_hour_and_minute() {
        assert_eq!(utc_hhmm(0), (0, 0));
        assert_eq!(utc_hhmm(13 * 3600 + 5 * 60 + 59), (13, 5));
        assert_eq!(utc_hhmm(86_400 + 61), (0, 1));
    }

    #[test]
    fn local_time_is_a_valid_clock_reading() {
        let (h, m) = hhmm(1_700_000_000);
        assert!(h < 24 && m < 60);
    }
}
