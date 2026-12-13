//! Typed parameters only. Neither IPC nor a saved profile can provide a filter string.
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Shape {
    Peak,
    Low,
    High,
}

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Band {
    enabled: bool,
    shape: Shape,
    hz: u32,
    gain: f64,
    q: f64,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Equalizer {
    enabled: bool,
    preamp: f64,
    limiter: bool,
    bands: [Band; 8],
}

impl Default for Equalizer {
    fn default() -> Self {
        Self {
            enabled: false,
            preamp: 0.,
            limiter: true,
            bands: [60, 125, 250, 500, 1000, 2500, 6000, 12000].map(|hz| Band {
                enabled: true,
                hz,
                gain: 0.,
                shape: match hz {
                    60 => Shape::Low,
                    12000 => Shape::High,
                    _ => Shape::Peak,
                },
                q: if matches!(hz, 60 | 12000) { 0.71 } else { 1. },
            }),
        }
    }
}

impl Equalizer {
    pub fn validate(&self) -> Result<(), String> {
        if !(-24.0..=12.0).contains(&self.preamp)
            || self.bands.iter().any(|b| {
                !(20..=20000).contains(&b.hz)
                    || !(-18.0..=18.0).contains(&b.gain)
                    || !(0.1..=12.).contains(&b.q)
            })
        {
            return Err("Проверь параметры эквалайзера".into());
        }
        Ok(())
    }

    pub(crate) fn filters(&self, meter: bool) -> Result<String, String> {
        self.validate()?;
        let mut filters = Vec::new();
        if self.enabled {
            let mut chain = vec![format!("volume={:.2}dB", self.preamp)];
            for b in self.bands.iter().filter(|b| b.enabled && b.gain != 0.) {
                let name = match b.shape {
                    Shape::Peak => "equalizer",
                    Shape::Low => "bass",
                    Shape::High => "treble",
                };
                chain.push(format!(
                    "{name}=f={}:t=q:w={:.2}:g={:.2}",
                    b.hz, b.q, b.gain
                ));
            }
            if self.limiter {
                chain.push("alimiter=limit=0.97:attack=5:release=80:level=0:latency=1".into());
            }
            filters.push(format!("@eq:lavfi=[{}]", chain.join(",")));
        }
        if meter {
            filters.push(crate::visualizer::FILTER.into());
        }
        Ok(filters.join(","))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bypass_preserves_meter_and_removes_limiter() {
        let mut eq = Equalizer::default();
        assert_eq!(eq.filters(false).unwrap(), "");
        assert_eq!(eq.filters(true).unwrap(), crate::visualizer::FILTER);
        eq.enabled = true;
        eq.bands[3].gain = -3.5;
        let s = eq.filters(true).unwrap();
        assert!(s.contains("equalizer=f=500:t=q:w=1.00:g=-3.50,alimiter"));
        assert!(s.ends_with(crate::visualizer::FILTER));
        eq.bands[3].enabled = false;
        assert!(!eq.filters(false).unwrap().contains("equalizer"));
    }
    #[test]
    fn rejects_invalid_bands_even_in_bypass() {
        let mut eq = Equalizer::default();
        eq.bands[0].q = f64::NAN;
        assert!(eq.filters(false).is_err());
        let mut value = serde_json::to_value(Equalizer::default()).unwrap();
        value["bands"][1]["shape"] = "peak,volume=100".into();
        assert!(serde_json::from_value::<Equalizer>(value).is_err());
    }
}
