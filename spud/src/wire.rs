//! What `spud` says to programs that connect to it, for those that macOS does
//! not let near its shared memory: the ones in the App Sandbox, and web pages.
//!
//! It is a WebSocket on port [`PORT`] of this Mac only (127.0.0.1). Clients
//! have nothing to say. Every message is a JSON object with all that the
//! sensors said last, about 100 a second:
//!
//! ```json
//! {"time":219399.2465,"pull":[0,0,-1],"turning":[0,0,0],"light":120.5,"colors":[1,2,3,4],"lid":110}
//! ```
//!
//! What a Mac has no sensor for is not in it. Clients leave out what they do
//! not know: later versions may have more.

use std::fmt;

use serde_json::Value;

use crate::sensor::{self, Report, Sensor};

/// The port on 127.0.0.1.
pub const PORT: u16 = 47783;

/// What the sensors said last.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Message {
    /// When the newest of it was measured. In seconds, on the clock of
    /// `mach_absolute_time`, which stands still while the Mac sleeps.
    pub time: f64,
    /// Where loose things on the Mac are pulled, and how strongly, in g: x is
    /// to the right, y to the screen, z up. Flat on a table it is 0, 0, -1.
    pub pull: Option<[f32; 3]>,
    /// The turning speed about the same axes, in degrees a second.
    pub turning: Option<[f32; 3]>,
    /// The light, in lux.
    pub light: Option<f32>,
    /// The light's four colour channels, bare numbers.
    pub colors: Option<[u32; 4]>,
    /// The angle the lid is open at, in degrees.
    pub lid: Option<f32>,
}

impl Message {
    /// Takes in what a sensor's report says, and tells whether it was a
    /// measurement.
    pub fn take(&mut self, report: &Report) -> bool {
        let bytes = report.bytes.as_slice();
        let axes = || sensor::motion(bytes).map(|axes| axes.map(|raw| raw as f32 / 65536.0));
        let taken = match report.sensor {
            Sensor::Accelerometer => axes().map(|axes| self.pull = Some(axes)),
            Sensor::Gyroscope => axes().map(|axes| self.turning = Some(axes)),
            // JSON has only finite numbers.
            Sensor::Light => sensor::lux(bytes).filter(|lux| lux.is_finite()).map(|lux| {
                self.light = Some(lux);
                self.colors = sensor::colors(bytes);
            }),
            Sensor::Lid => sensor::lid_angle(bytes).map(|angle| self.lid = Some(angle)),
        }
        .is_some();
        if taken {
            // Two sensors' reports may come in the wrong order.
            self.time = self.time.max(report.time);
        }
        taken
    }

    /// The message that this JSON is.
    pub fn parse(json: &[u8]) -> Option<Self> {
        let json: Value = serde_json::from_slice(json).ok()?;
        let number = |name| Some(json.get(name)?.as_f64()? as f32);
        Some(Self {
            time: json.get("time")?.as_f64()?,
            pull: list(json.get("pull"), |axis| Some(axis.as_f64()? as f32)),
            turning: list(json.get("turning"), |axis| Some(axis.as_f64()? as f32)),
            light: number("light"),
            colors: list(json.get("colors"), |color| color.as_u64()?.try_into().ok()),
            lid: number("lid"),
        })
    }
}

/// A list of exactly so many.
fn list<T, const N: usize>(
    json: Option<&Value>,
    one: impl Fn(&Value) -> Option<T>,
) -> Option<[T; N]> {
    let all: Option<Vec<T>> = json?.as_array()?.iter().map(one).collect();
    all?.try_into().ok()
}

/// Its JSON. The digits that say nothing are left out.
impl fmt::Display for Message {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{{\"time\":{}", short(self.time, 4))?;
        for (name, axes, places) in [("pull", self.pull, 4), ("turning", self.turning, 2)] {
            if let Some(axes) = axes {
                let [x, y, z] = axes.map(|axis| short(axis.into(), places));
                write!(f, ",\"{name}\":[{x},{y},{z}]")?;
            }
        }
        if let Some(lux) = self.light {
            write!(f, ",\"light\":{}", short(lux.into(), 3))?;
        }
        if let Some([a, b, c, d]) = self.colors {
            write!(f, ",\"colors\":[{a},{b},{c},{d}]")?;
        }
        if let Some(angle) = self.lid {
            write!(f, ",\"lid\":{angle}")?;
        }
        f.write_str("}")
    }
}

/// Rounded to so many decimal places, and never "-0".
fn short(value: f64, places: i32) -> f64 {
    let scale = 10f64.powi(places);
    (value * scale).round() / scale + 0.0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn whole() -> Message {
        Message {
            time: 219_399.246_5,
            pull: Some([0.0, -0.3071, -1.0]),
            turning: Some([0.0, 12.5, -300.0]),
            light: Some(120.5),
            colors: Some([1, 2, 3, u32::MAX]),
            lid: Some(110.0),
        }
    }

    #[test]
    fn a_message_survives_the_trip() {
        for message in [
            whole(),
            Message {
                lid: None,
                turning: None,
                ..whole()
            },
        ] {
            assert_eq!(
                Message::parse(message.to_string().as_bytes()),
                Some(message)
            );
        }
    }

    #[test]
    fn the_json_is_as_documented_and_short() {
        let mut message = whole();
        message.time = 219_399.246_574_250_02;
        message.pull = Some([-0.000_01, -0.307_098_4, -1.0]);
        message.turning = Some([0.183_105_47, 0.0, 0.0]);
        message.colors = Some([1, 2, 3, 4]);
        assert_eq!(
            message.to_string(),
            r#"{"time":219399.2466,"pull":[0,-0.3071,-1],"turning":[0.18,0,0],"light":120.5,"colors":[1,2,3,4],"lid":110}"#
        );
    }

    #[test]
    fn what_is_unknown_is_left_out() {
        let more = br#"{"time":1,"lid":2,"smell":[3],"pull":[1,2]}"#;
        let wanted = Message {
            time: 1.0,
            lid: Some(2.0),
            ..Message::default()
        };
        assert_eq!(Message::parse(more), Some(wanted));
        assert_eq!(Message::parse(b"spud"), None);
        assert_eq!(Message::parse(br#"{"lid":2}"#), None);
    }

    #[test]
    fn a_report_changes_only_its_own_part() {
        let mut message = whole();
        let lid = Report {
            sensor: Sensor::Lid,
            time: 219_400.0,
            bytes: vec![1, 90, 0],
        };
        assert!(message.take(&lid));
        assert_eq!(
            message,
            Message {
                time: 219_400.0,
                lid: Some(90.0),
                ..whole()
            }
        );

        let mut bytes = vec![0; sensor::LIGHT_REPORT];
        bytes[40..44].copy_from_slice(&f32::NAN.to_le_bytes());
        let before = message;
        assert!(!message.take(&Report {
            sensor: Sensor::Light,
            time: 219_401.0,
            bytes
        }));
        assert_eq!(message, before);
    }
}
