//! Turns values into text for the interface.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// A size in 1024-based units, such as "512 MB" or "3.9 GB"; "—" when it is unknown or zero.
pub fn size(bytes: Option<u64>) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let Some(bytes) = bytes.filter(|&b| b > 0) else {
        return "—".into();
    };

    let mut size = bytes as f64;
    let mut unit = 0;
    while size >= 1024.0 && unit < UNITS.len() - 1 {
        size /= 1024.0;
        unit += 1;
    }

    if unit >= 3 { format!("{size:.1} {}", UNITS[unit]) } else { format!("{} {}", size.round(), UNITS[unit]) }
}

/// The two largest units of a duration, such as "3 h 5 min".
pub fn duration(time: Duration) -> String {
    let seconds = time.as_secs();
    let (days, hours, minutes) = (seconds / 86400, seconds / 3600, seconds / 60);
    if days > 0 {
        format!("{days} d {} h", hours % 24)
    } else if hours > 0 {
        format!("{hours} h {} min", minutes % 60)
    } else if minutes > 0 {
        format!("{minutes} min")
    } else {
        format!("{seconds} s")
    }
}

/// How long something has been running, such as "1:05" or "1:02:09".
pub fn elapsed(time: Duration) -> String {
    let seconds = time.as_secs();
    match seconds / 3600 {
        0 => format!("{}:{:02}", seconds / 60, seconds % 60),
        hours => format!("{hours}:{:02}:{:02}", seconds / 60 % 60, seconds % 60),
    }
}

const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

/// The day of "2026-10-01T09:30:00Z", written like `date` does.
pub fn iso_date(text: &str) -> Option<String> {
    let mut parts = text.split('T').next()?.split('-').map(|part| part.parse::<usize>().ok());
    let (year, month, day) = (parts.next()??, parts.next()??, parts.next()??);
    Some(format!("{day} {} {year}", MONTHS.get(month.checked_sub(1)?)?))
}

/// A day, such as "5 Mar 2026". `offset` is how far the local time is ahead of UTC, in seconds.
pub fn date(time: SystemTime, offset: i64) -> String {
    let seconds = time.duration_since(UNIX_EPOCH).map_or(0, |time| time.as_secs() as i64);

    // Counted from 1 March of the year 0, so a leap day is the last day of its year.
    let days = (seconds + offset).div_euclid(86400) + 719_468;
    let era = days.div_euclid(146_097);
    let day_of_era = days.rem_euclid(146_097);
    let year_of_era = (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month + 2) / 5 + 1;
    let year = era * 400 + year_of_era + i64::from(month >= 10);
    format!("{day} {} {year}", MONTHS[(month as usize + 2) % 12])
}
