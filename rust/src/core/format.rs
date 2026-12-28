//! Turns values into text for the interface.

use std::time::Duration;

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
