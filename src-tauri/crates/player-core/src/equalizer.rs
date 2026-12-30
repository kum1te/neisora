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
    #[serde(default)]
    normalize: bool,
    #[serde(default = "default_bounded")]
    bounded: bool,
    #[serde(default = "default_gain")]
    max_gain: u8,
    #[serde(default = "default_target")]
    target_lufs: i8,
    #[serde(default = "default_peak")]
    peak_dbtp: i8,
    enabled: bool,
    preamp: f64,
    limiter: bool,
    bands: [Band; 8],
}

fn default_bounded() -> bool {
    true
}
fn default_gain() -> u8 {
    12
}
fn default_target() -> i8 {
    -14
}
fn default_peak() -> i8 {
    -1
}

impl Default for Equalizer {
    fn default() -> Self {
        Self {
            enabled: false,
            normalize: false,
            bounded: true,
            max_gain: 12,
            target_lufs: default_target(),
            peak_dbtp: default_peak(),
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
        if self.max_gain > 12
            || !(-24..=-10).contains(&self.target_lufs)
            || !(-6..=-1).contains(&self.peak_dbtp)
            || !(-24.0..=12.0).contains(&self.preamp)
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
        // Measure the processed signal, including any EQ boost. Keep the
        // dynamic processor independent of EQ bypass and the user's volume.
        if self.normalize {
            if self.bounded {
                let max = 10_f64.powf(self.max_gain as f64 / 20.);
                let rms = 10_f64.powf(self.target_lufs as f64 / 20.);
                let peak = 10_f64.powf(self.peak_dbtp as f64 / 20.);
                filters.push(format!("@normalize:lavfi=[dynaudnorm=f=250:g=15:m={max:.6}:r={rms:.6}:p={peak:.6}:n=true:t=0.001,alimiter=limit={peak:.6}:level=0:latency=1]"));
            } else {
                filters.push(format!(
                    "@normalize:lavfi=[loudnorm=I={}:TP={}:LRA=20:linear=false,aresample=48000]",
                    self.target_lufs, self.peak_dbtp
                ));
            }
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
    fn normalization_survives_eq_bypass_and_legacy_profiles() {
        let mut old = serde_json::to_value(Equalizer::default()).unwrap();
        for field in [
            "normalize",
            "bounded",
            "max_gain",
            "target_lufs",
            "peak_dbtp",
        ] {
            old.as_object_mut().unwrap().remove(field);
        }
        let mut eq: Equalizer = serde_json::from_value(old).unwrap();
        assert_eq!(eq.filters(false).unwrap(), "");
        eq.normalize = true;
        eq.bounded = false;
        let filter = eq.filters(false).unwrap();
        assert!(filter.starts_with("@normalize:lavfi=[loudnorm=I=-14:TP=-1:"));
        eq.enabled = true;
        let graph = eq.filters(true).unwrap();
        assert!(graph.find("alimiter").unwrap() < graph.find("@normalize").unwrap());
        assert!(graph.ends_with(crate::visualizer::FILTER));
        eq.target_lufs = -9;
        assert!(eq.filters(false).is_err());
        eq.target_lufs = -18;
        eq.peak_dbtp = 1;
        assert!(eq.filters(false).is_err());
    }
    #[test]
    fn bounded_gain_is_validated_and_stereo_coupled() {
        let mut eq = Equalizer::default();
        eq.normalize = true;
        assert!(eq.filters(false).unwrap().contains("m=3.981072"));
        assert!(eq.filters(false).unwrap().contains("n=true:t=0.001"));
        eq.max_gain = 0;
        assert!(eq.filters(false).unwrap().contains("m=1.000000"));
        eq.max_gain = 13;
        assert!(eq.filters(false).is_err());
    }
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
