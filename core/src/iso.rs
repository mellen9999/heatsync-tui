//! the server's timestamps (`2026-10-04T20:00:00.000Z`) as unix seconds.

/// only the shape the server sends; anything else is `None`.
pub fn parse(s: &str) -> Option<i64> {
    let b = s.as_bytes();
    if b.len() < 19
        || b[4] != b'-'
        || b[7] != b'-'
        || b[10] != b'T'
        || b[13] != b':'
        || b[16] != b':'
    {
        return None;
    }
    // digits only: `parse` alone would take a sign (`+1`, `-1`) as a number
    let n = |r: std::ops::Range<usize>| {
        let f = s.get(r)?;
        f.bytes()
            .all(|c| c.is_ascii_digit())
            .then(|| f.parse::<i64>().ok())?
    };
    let (y, m, d) = (n(0..4)?, n(5..7)?, n(8..10)?);
    let (hh, mm, ss) = (n(11..13)?, n(14..16)?, n(17..19)?);
    let leap = y % 4 == 0 && (y % 100 != 0 || y % 400 == 0);
    let month_days = match m {
        2 if leap => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    };
    if !(1..=12).contains(&m) || !(1..=month_days).contains(&d) || hh > 23 || mm > 59 || ss > 59 {
        return None;
    }
    // days from civil (Howard Hinnant)
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146097 + doe - 719468;
    Some(days * 86400 + hh * 3600 + mm * 60 + ss)
}

/// unix milliseconds as the server writes them: `2026-10-30T22:26:51.099Z`.
pub fn format(ms: i64) -> String {
    let (secs, rem) = (ms.div_euclid(1000), ms.rem_euclid(1000));
    let days = secs.div_euclid(86400);
    let t = secs.rem_euclid(86400);
    // civil from days (Howard Hinnant)
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}.{rem:03}Z",
        t / 3600,
        t % 3600 / 60,
        t % 60
    )
}

#[cfg(test)]
mod format_tests {
    use super::*;

    #[test]
    fn only_a_real_time_in_the_servers_shape_reads() {
        assert_eq!(parse("2026-10-30T22:26:51.099Z"), Some(1793399211));
        assert_eq!(parse("2024-02-29T00:00:00Z"), Some(1709164800));
        for bad in [
            "+026-10-30T22:26:51Z",
            "2026-+1-30T22:26:51Z",
            "2026-10--1T22:26:51Z",
            "2026-10-30T+2:26:51Z",
            "2026-10-30T22:-6:51Z",
            "2026-10-30T22:26:+1Z",
            "2026-13-01T00:00:00Z",
            "2026-00-10T00:00:00Z",
            "2026-02-29T00:00:00Z",
            "2026-04-31T00:00:00Z",
            "2026-10-30T24:00:00Z",
            "2026-10-30T23:60:00Z",
            "2026-10-30T23:59:60Z",
            "",
        ] {
            assert_eq!(parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn what_is_written_reads_back() {
        for ms in [0, 1793399211099, 951782400000, 1709164799999] {
            assert_eq!(parse(&format(ms)), Some(ms.div_euclid(1000)));
        }
        assert_eq!(format(1793399211099), "2026-10-30T22:26:51.099Z");
    }
}
