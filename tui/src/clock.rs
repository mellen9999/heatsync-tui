//! local wall-clock for line timestamps — libc's localtime on unix, the system's own time zone on
//! windows (no date-time dependency for one `HH:MM`).

use std::time::{SystemTime, UNIX_EPOCH};

/// unix time in milliseconds.
pub(crate) fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

/// unix seconds now.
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
    local(secs).map_or_else(
        || utc_hhmm(secs),
        |t| (u32::from(t.hour), u32::from(t.minute)),
    )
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
    let secs = now_secs();
    local(secs).map_or_else(|| utc_month(secs), |t| u32::from(t.month))
}

/// seconds from windows' own zero (1601-01-01) to the unix one (1970-01-01).
#[cfg(any(windows, test))]
const WINDOWS_EPOCH: u64 = 11_644_473_600;

/// a unix time as windows counts it: 100ns ticks since 1601. none if it does not fit.
#[cfg(any(windows, test))]
fn filetime_ticks(secs: u64) -> Option<u64> {
    secs.checked_add(WINDOWS_EPOCH)?.checked_mul(10_000_000)
}

/// windows' broken-down time (SYSTEMTIME), all sixteen bits a field.
#[cfg(windows)]
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct WinTime {
    year: u16,
    month: u16,
    day_of_week: u16,
    day: u16,
    hour: u16,
    minute: u16,
    second: u16,
    millis: u16,
}

/// the local month, hour and minute of a unix time, by the zone the system is set to and the rules
/// (summer time included) it had on that day. none if windows will not say.
#[cfg(windows)]
fn local(secs: u64) -> Option<WinTime> {
    #[repr(C)]
    struct FileTime {
        low: u32,
        high: u32,
    }
    extern "system" {
        fn FileTimeToSystemTime(file: *const FileTime, out: *mut WinTime) -> i32;
        fn SystemTimeToTzSpecificLocalTime(
            zone: *const u8,
            utc: *const WinTime,
            out: *mut WinTime,
        ) -> i32;
    }
    let ticks = filetime_ticks(secs)?;
    let file = FileTime {
        low: ticks as u32,
        high: (ticks >> 32) as u32,
    };
    let (mut utc, mut here) = (WinTime::default(), WinTime::default());
    // SAFETY: each call reads the struct it is given and writes only into the one `out` points at, both
    // alive and the size the api wants. a null zone is the one the system is set to; a zero return is
    // a failure and nothing is read.
    unsafe {
        if FileTimeToSystemTime(&file, &mut utc) == 0
            || SystemTimeToTzSpecificLocalTime(std::ptr::null(), &utc, &mut here) == 0
        {
            return None;
        }
    }
    (here.hour < 24 && here.minute < 60 && (1..=12).contains(&here.month)).then_some(here)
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

/// the clock with seconds: `14:05:09`, or `2:05:09pm` for 12h. the width is fixed like [`label`]'s
/// (8 columns, or 10 in 12h).
pub(crate) fn label_s(h: u32, m: u32, s: u32, twelve: bool) -> String {
    let plain = label(h, m, twelve);
    if twelve {
        // `hh:mm` + `am` -> `hh:mm:ss` + `am`
        let (hm, ampm) = plain.split_at(plain.len() - 2);
        format!("{hm}:{s:02}{ampm}")
    } else {
        format!("{plain}:{s:02}")
    }
}

/// the seconds of a unix timestamp. every zone's offset is whole minutes, so local seconds are utc seconds.
pub(crate) fn sec_of(secs: u64) -> u32 {
    (secs % 60) as u32
}

/// the local day of a unix timestamp, `2026-12-18` (a chat log's file name); the utc day if the system
/// will not say.
#[cfg(unix)]
pub(crate) fn local_day(secs: u64) -> String {
    let t = secs as _;
    // SAFETY: localtime_r writes only into the zeroed tm we hand it.
    let tm = unsafe {
        let mut tm: libc::tm = std::mem::zeroed();
        if libc::localtime_r(&t, &mut tm).is_null() {
            return utc_day(secs);
        }
        tm
    };
    format!(
        "{:04}-{:02}-{:02}",
        tm.tm_year + 1900,
        tm.tm_mon % 12 + 1,
        tm.tm_mday
    )
}

#[cfg(not(unix))]
pub(crate) fn local_day(secs: u64) -> String {
    local(secs).map_or_else(
        || utc_day(secs),
        |t| format!("{:04}-{:02}-{:02}", t.year, t.month, t.day),
    )
}

/// the utc day of a unix timestamp, `2026-12-18`.
fn utc_day(secs: u64) -> String {
    let z = (secs / 86400) as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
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
        // with seconds: the same shapes, `:ss` before the am/pm
        assert_eq!(label_s(14, 5, 9, false), "14:05:09");
        assert_eq!(label_s(14, 5, 9, true).trim(), "2:05:09pm");
        assert_eq!(label_s(0, 0, 0, true).trim(), "12:00:00am");
        assert!((0..24).all(|h| label_s(h, 9, 59, true).len() == 10));
        assert!((0..24).all(|h| label_s(h, 9, 59, false).len() == 8));
        assert_eq!(sec_of(13 * 3600 + 5 * 60 + 59), 59);
    }

    #[test]
    fn utc_fallback_reads_hour_and_minute() {
        assert_eq!(utc_hhmm(0), (0, 0));
        assert_eq!(utc_hhmm(13 * 3600 + 5 * 60 + 59), (13, 5));
        assert_eq!(utc_hhmm(86_400 + 61), (0, 1));
    }

    #[test]
    fn a_unix_time_becomes_the_tick_count_windows_counts_from_1601() {
        // the unix zero is 11,644,473,600 seconds after windows' (the number every FILETIME doc gives)
        assert_eq!(filetime_ticks(0), Some(116_444_736_000_000_000));
        // 2023-11-14 22:13:20 utc
        assert_eq!(filetime_ticks(1_700_000_000), Some(133_444_736_000_000_000));
        // too far out to count: no answer, never a wrapped one
        assert_eq!(filetime_ticks(u64::MAX), None);
        assert_eq!(filetime_ticks(u64::MAX / 10_000_000), None);
    }

    #[test]
    fn a_day_reads_as_a_file_name() {
        assert_eq!(utc_day(0), "1970-01-01");
        assert_eq!(utc_day(1_766_016_000), "2025-12-18");
        assert_eq!(utc_day(951_782_400), "2000-02-29");
        let d = local_day(now_secs());
        assert_eq!(d.len(), 10, "{d}");
    }

    #[test]
    fn local_time_is_a_valid_clock_reading() {
        let (h, m) = hhmm(1_700_000_000);
        assert!(h < 24 && m < 60);
    }
}
