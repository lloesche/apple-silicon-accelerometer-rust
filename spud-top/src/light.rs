//! How light it is.

use std::time::{Duration, Instant};

use spud::sensor::{self, LIGHT_REPORT};

use crate::history::History;

/// The light now, and over the last minutes.
#[derive(Debug, Default)]
pub struct Light {
    /// In lux; nothing before the first report.
    pub lux: Option<f32>,
    /// One value a second.
    pub past: History<f32, 300>,
    noted: Option<Instant>,
}

impl Light {
    /// Takes the sensor's latest report.
    pub fn take(&mut self, report: &[u8; LIGHT_REPORT]) {
        self.lux = sensor::lux(report);
    }

    /// To be called often: notes the light once a second.
    pub fn note(&mut self) {
        let due = self
            .noted
            .is_none_or(|noted| noted.elapsed() >= Duration::from_secs(1));
        if let (true, Some(lux)) = (due, self.lux) {
            self.noted = Some(Instant::now());
            self.past.push(lux);
        }
    }
}

/// What so much light is like.
pub fn like(lux: f32) -> &'static str {
    match lux {
        ..1.0 => "dark",
        ..50.0 => "dim",
        ..300.0 => "a lit room",
        ..1000.0 => "a bright room",
        ..20_000.0 => "daylight",
        _ => "sunshine",
    }
}
