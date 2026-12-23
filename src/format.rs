//! Values as people read them, in the texts that the backend writes. The page formats the others.

use std::time::{SystemTime, UNIX_EPOCH};

/// A duration: "3.2s", "4m10s", "2h05m", "3d04h".
pub fn duration(seconds: f64) -> String {
    let whole = seconds.max(0.0) as u64;
    if whole < 60 {
        format!("{:.1}s", (seconds.max(0.0) * 10.0).floor() / 10.0)
    } else if whole < 3600 {
        format!("{}m{:02}s", whole / 60, whole % 60)
    } else if whole < 86400 {
        format!("{}h{:02}m", whole / 3600, whole / 60 % 60)
    } else {
        format!("{}d{:02}h", whole / 86400, whole / 3600 % 24)
    }
}

/// "1 app", "3 apps".
pub fn count(number: usize, what: &str) -> String {
    format!("{number} {what}{}", if number == 1 { "" } else { "s" })
}

/// `time` in milliseconds since the epoch.
pub fn milliseconds(time: SystemTime) -> i64 {
    time.duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
}

/// Now, in milliseconds since the epoch.
pub fn now_ms() -> i64 {
    milliseconds(SystemTime::now())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_are_written_for_people() {
        assert_eq!(duration(3.27), "3.2s");
        assert_eq!(duration(250.0), "4m10s");
        assert_eq!(duration(7500.0), "2h05m");
        assert_eq!(duration(-1.0), "0.0s");
        assert_eq!(count(1, "app"), "1 app");
        assert_eq!(count(0, "file"), "0 files");
    }
}
