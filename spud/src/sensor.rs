//! The sensors, and what their reports say.

use std::fmt;

/// A sensor `spud` shares.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sensor {
    /// Acceleration on three axes, gravity included.
    Accelerometer,
    /// Turning speed on three axes.
    Gyroscope,
    /// Ambient light: its strength and four colour channels.
    Light,
    /// The angle the lid is open at.
    Lid,
}

impl Sensor {
    /// Every sensor.
    pub const ALL: [Self; 4] = [Self::Accelerometer, Self::Gyroscope, Self::Light, Self::Lid];

    /// The HID usage page and usage macOS lists the sensor under.
    pub const fn usage(self) -> (i64, i64) {
        match self {
            Self::Accelerometer => (0xFF00, 3),
            Self::Gyroscope => (0xFF00, 9),
            Self::Light => (0xFF00, 4),
            Self::Lid => (0x0020, 138),
        }
    }

    /// Whether it senses motion, and so is never silent.
    pub const fn is_motion(self) -> bool {
        matches!(self, Self::Accelerometer | Self::Gyroscope)
    }

    /// The sensor listed under this usage page and usage.
    pub fn from_usage(page: i64, usage: i64) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.usage() == (page, usage))
    }
}

impl fmt::Display for Sensor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Accelerometer => "accelerometer",
            Self::Gyroscope => "gyroscope",
            Self::Light => "light sensor",
            Self::Lid => "lid sensor",
        })
    }
}

/// One report, as the sensor sent it.
#[derive(Clone, Debug)]
pub struct Report {
    /// The sensor it is from.
    pub sensor: Sensor,
    /// When it was measured, in seconds on the clock of
    /// `mach_absolute_time` (Python's `time.monotonic`).
    pub time: f64,
    /// Its bytes.
    pub bytes: Vec<u8>,
}

/// The length of a light report, which is shared whole.
pub const LIGHT_REPORT: usize = 122;

/// The strength of the light in a light report, in lux. `None` for a report
/// of another length.
pub fn lux(bytes: &[u8]) -> Option<f32> {
    let bytes: &[u8; LIGHT_REPORT] = bytes.try_into().ok()?;
    Some(f32::from_le_bytes([
        bytes[40], bytes[41], bytes[42], bytes[43],
    ]))
}

/// The four colour channels of a light report: bare numbers, nobody has said
/// which is which. `None` for a report of another length.
pub fn colors(bytes: &[u8]) -> Option<[u32; 4]> {
    let bytes: &[u8; LIGHT_REPORT] = bytes.try_into().ok()?;
    Some([20, 24, 28, 32].map(|at: usize| {
        u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
    }))
}

/// The x, y and z of an accelerometer or gyroscope report: 65536 is 1 g,
/// or 1 degree a second. `None` for a report of another kind.
pub fn motion(bytes: &[u8]) -> Option<[i32; 3]> {
    let bytes: &[u8; 22] = bytes.try_into().ok()?;
    let axis =
        |at: usize| i32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]);
    Some([axis(6), axis(10), axis(14)])
}

/// The angle of a lid report, in degrees. `None` for the other reports the
/// lid sensor sends.
pub fn lid_angle(bytes: &[u8]) -> Option<f32> {
    match *bytes {
        [1, low, high, ..] => Some(f32::from(u16::from_le_bytes([low, high]) & 0x1FF)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn motion_is_three_signed_numbers_after_six_bytes() {
        let mut report = [0xAA; 22];
        report[6..10].copy_from_slice(&65536i32.to_le_bytes());
        report[10..14].copy_from_slice(&(-1i32).to_le_bytes());
        report[14..18].copy_from_slice(&i32::MIN.to_le_bytes());
        assert_eq!(motion(&report), Some([65536, -1, i32::MIN]));
        assert_eq!(motion(&report[..21]), None);
        assert_eq!(motion(&[0; 23]), None);
    }

    #[test]
    fn the_lid_angle_is_nine_bits_of_the_first_kind_of_report() {
        assert_eq!(lid_angle(&[1, 0x68, 0xFF]), Some(360.0));
        assert_eq!(lid_angle(&[1, 90, 0, 7]), Some(90.0));
        assert_eq!(lid_angle(&[2, 90, 0]), None);
        assert_eq!(lid_angle(&[1, 90]), None);
    }

    #[test]
    fn the_light_is_a_number_in_a_whole_report() {
        let mut report = [0xAA; LIGHT_REPORT];
        report[40..44].copy_from_slice(&120.5f32.to_le_bytes());
        assert_eq!(lux(&report), Some(120.5));
        for (i, at) in [20, 24, 28, 32].into_iter().enumerate() {
            report[at..at + 4].copy_from_slice(&(i as u32 + 7).to_le_bytes());
        }
        assert_eq!(colors(&report), Some([7, 8, 9, 10]));
        assert_eq!(lux(&report[1..]), None);
    }

    #[test]
    fn a_usage_names_its_sensor() {
        for sensor in Sensor::ALL {
            let (page, usage) = sensor.usage();
            assert_eq!(Sensor::from_usage(page, usage), Some(sensor));
        }
        assert_eq!(Sensor::from_usage(0xFF00, 255), None);
    }
}
