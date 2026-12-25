//! The samples' clock, and the one on the wall.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// What the clock on the wall showed at `time` on the samples' clock
/// (`mach_absolute_time`, in seconds). That one stands still while the Mac
/// sleeps, so this has to be asked at once.
pub fn wall(time: f64) -> SystemTime {
    let mut now = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: a clock macOS has, read into `now`.
    unsafe { libc::clock_gettime(libc::CLOCK_UPTIME_RAW, &mut now) };
    let now = now.tv_sec as f64 + now.tv_nsec as f64 * 1e-9;
    let ago = Duration::try_from_secs_f64(now - time).unwrap_or_default();
    SystemTime::now().checked_sub(ago).unwrap_or(UNIX_EPOCH)
}

/// The time of day where the Mac is, as 16:26:44.
pub fn time_of_day(time: SystemTime) -> String {
    let since = time.duration_since(UNIX_EPOCH).unwrap_or_default();
    let seconds = since.as_secs() as libc::time_t;
    // SAFETY: zeros are a valid `tm`, which `localtime_r` fills.
    let parts = unsafe {
        let mut parts: libc::tm = std::mem::zeroed();
        libc::localtime_r(&seconds, &mut parts);
        parts
    };
    format!(
        "{:02}:{:02}:{:02}",
        parts.tm_hour, parts.tm_min, parts.tm_sec
    )
}
