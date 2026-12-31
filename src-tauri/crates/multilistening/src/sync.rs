//! Clock-independent synchronization. Host samples carry their age; transport
//! adds measured half-RTT. Wall-clock time and seek distance are never listens.
use crate::protocol::{Snapshot, MAX_POSITION};
use std::time::{Duration, Instant};

pub const STALE_AFTER: Duration = Duration::from_secs(8);
pub const SEEK_THRESHOLD: f64 = 0.35;
const SEEK_COOLDOWN: Duration = Duration::from_secs(2);

#[derive(Clone, Debug)]
pub struct Sample {
    pub state: Snapshot,
    pub received: Instant,
    pub age: Duration,
    pub latency: Duration,
}
impl Sample {
    pub fn position(&self, now: Instant) -> f64 {
        let elapsed = if self.state.advancing() {
            (now.saturating_duration_since(self.received) + self.age + self.latency).as_secs_f64()
        } else {
            0.0
        };
        let duration = self.state.track.as_ref().map_or(0.0, |t| t.duration);
        (self.state.position + elapsed).clamp(
            0.0,
            if duration > 0.0 {
                duration
            } else {
                MAX_POSITION
            },
        )
    }
    pub fn stale(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.received) + self.age > STALE_AFTER
    }
}
#[derive(Default)]
pub struct Follower {
    latest: Option<Sample>,
    last_seek: Option<Instant>,
}
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Decision {
    pub load: bool,
    pub pause: bool,
    pub seek: Option<f64>,
    pub stale: bool,
}
impl Follower {
    /// A replayed/late state cannot switch the listener back to an old track.
    pub fn accept(&mut self, sample: Sample) -> bool {
        if !sample.state.valid()
            || sample.age > STALE_AFTER
            || sample.latency > Duration::from_secs(5)
            || self.latest.as_ref().is_some_and(|last| {
                sample.state.sequence <= last.state.sequence
                    || sample.state.generation < last.state.generation
                    || (sample.state.generation == last.state.generation
                        && sample.state.track.as_ref().map(|t| &t.id)
                            != last.state.track.as_ref().map(|t| &t.id))
            })
        {
            return false;
        }
        self.latest = Some(sample);
        true
    }
    pub fn latest(&self) -> Option<&Sample> {
        self.latest.as_ref()
    }
    pub fn decide(
        &mut self,
        now: Instant,
        generation: Option<u64>,
        position: f64,
        buffering: bool,
    ) -> Decision {
        let Some(sample) = self.latest.as_ref() else {
            return Decision {
                pause: true,
                ..Default::default()
            };
        };
        if sample.stale(now) {
            return Decision {
                pause: true,
                stale: true,
                ..Default::default()
            };
        }
        let desired_pause = !sample.state.advancing();
        // An inactive/paused host must never make a listener open new audio.
        let load = sample.state.active
            && !desired_pause
            && sample.state.track.is_some()
            && generation != Some(sample.state.generation);
        let target = sample.position(now);
        let seek = if !load
            && generation == Some(sample.state.generation)
            && !buffering
            && (target - position).abs() > SEEK_THRESHOLD
            && self
                .last_seek
                .is_none_or(|last| now.saturating_duration_since(last) >= SEEK_COOLDOWN)
        {
            self.last_seek = Some(now);
            Some(target)
        } else {
            None
        };
        Decision {
            load,
            pause: desired_pause,
            seek,
            stale: false,
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::Track;
    fn sample(now: Instant) -> Sample {
        Sample {
            state: Snapshot {
                sequence: 1,
                generation: 2,
                track: Some(Track {
                    id: "abcdefghijk".into(),
                    title: "A".into(),
                    artist: "B".into(),
                    duration: 180.0,
                }),
                position: 10.,
                paused: false,
                buffering: false,
                active: true,
            },
            received: now,
            age: Duration::from_millis(100),
            latency: Duration::from_millis(50),
        }
    }
    #[test]
    fn advances_from_measured_age_without_wall_clock() {
        let now = Instant::now();
        let s = sample(now);
        assert!((s.position(now + Duration::from_secs(2)) - 12.15).abs() < 0.001);
        let mut paused = s.clone();
        paused.state.paused = true;
        assert_eq!(paused.position(now + Duration::from_secs(2)), 10.);
        paused.state.paused = false;
        paused.state.buffering = true;
        assert_eq!(paused.position(now + Duration::from_secs(2)), 10.);
    }
    #[test]
    fn old_replies_and_changed_identity_with_same_generation_are_ignored() {
        let now = Instant::now();
        let s = sample(now);
        let mut f = Follower::default();
        assert!(f.accept(s.clone()));
        assert!(!f.accept(s.clone()));
        let mut other = s.clone();
        other.state.sequence += 1;
        other.state.track.as_mut().unwrap().id = "zyxwvutsrqp".into();
        assert!(!f.accept(other.clone()));
        other.state.generation += 1;
        assert!(f.accept(other));
        let mut old = s;
        old.state.sequence = 100;
        assert!(!f.accept(old));
    }
    #[test]
    fn latency_does_not_cause_continuous_seeks_and_stale_host_pauses() {
        let now = Instant::now();
        let mut f = Follower::default();
        assert!(f.accept(sample(now)));
        assert_eq!(f.decide(now, Some(2), 10.0, false).seek, None);
        assert!(f.decide(now, None, 0., false).load);
        assert!(f.decide(now, Some(2), 1., false).seek.is_some());
        assert!(f
            .decide(now + Duration::from_millis(500), Some(2), 1., false)
            .seek
            .is_none());
        let d = f.decide(now + Duration::from_secs(9), Some(2), 10., false);
        assert!(d.pause && d.stale && !d.load);
    }
    #[test]
    fn paused_room_never_autoplays_a_new_track() {
        let now = Instant::now();
        let mut s = sample(now);
        s.state.paused = true;
        let mut f = Follower::default();
        assert!(f.accept(s));
        let d = f.decide(now, None, 0., false);
        assert!(d.pause && !d.load);
    }
}
