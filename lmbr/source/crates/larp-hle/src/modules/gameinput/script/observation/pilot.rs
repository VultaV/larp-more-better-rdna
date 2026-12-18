// SPDX-License-Identifier: GPL-3.0-or-later
//! Replay short pedal and steering curves through the existing virtual pad.
//! A run must have boarded, and the game's existing input adapter must still
//! report the local driver. A lost seat, a menu or a missed step stops replay.
use super::{Duration, PadState};
mod guide;

#[derive(Debug)]
struct Leg {
    end_ms: u64,
    steer: i16,
    pedal: Option<i16>,
}
pub(super) struct Pilot {
    legs: Vec<Leg>,
    current: Option<usize>,
    guide: Option<guide::Guide>,
}

fn level(s: &str) -> Option<i16> {
    let v = s.parse::<i16>().ok()?;
    ((-100..=100).contains(&v) && v.to_string() == s).then_some(v)
}

impl Pilot {
    pub(super) fn parse(s: &str, ticks: u64) -> Option<Self> {
        if !(1..=1440).contains(&ticks) {
            return None;
        }
        let mut legs = Vec::new();
        let mut total = 0;
        for leg in s.strip_prefix("drive-")?.split('.') {
            let mut fields = leg.split('_');
            let time = fields.next()?;
            let t = time.parse::<u64>().ok()?;
            if !(1..=80).contains(&t) || time != t.to_string() || legs.len() >= 64 {
                return None;
            }
            let steer = level(fields.next()?)?;
            let pedal = match fields.next()? {
                "h" => None,
                p => Some(level(p)?),
            };
            if fields.next().is_some() {
                return None;
            }
            total += t;
            legs.push(Leg {
                end_ms: total * 50,
                steer,
                pedal,
            });
        }
        if total != ticks {
            return None;
        }
        let guide = match std::env::var_os("JJAM_RDNA_GUIDE") {
            Some(raw) => Some(guide::Guide::parse(raw.to_str()?, s, ticks)?),
            None => None,
        };
        Some(Self {
            legs,
            current: None,
            guide,
        })
    }

    /// Only occupy slot zero while the adapter recognizes the driving seat.
    /// Leave unrelated buttons, camera, and hardware state intact.
    pub(super) fn apply(
        &mut self,
        pad: &mut PadState,
        elapsed: Duration,
        ordinal: u32,
        frame: u64,
    ) -> bool {
        let ms = elapsed.as_millis() as u64;
        let index = self.legs.partition_point(|x| x.end_ms <= ms);
        let Some(l) = self.legs.get(index) else {
            return false;
        };
        if self.current != Some(index) {
            if index != self.current.map_or(0, |i| i + 1) {
                return false;
            }
            self.current = Some(index);
            tracing::info!(ordinal, index, ms, frame, "RDNA pilot edge");
        }
        let mut steer = f32::from(l.steer) / 100.0;
        let mut throttle = f32::from(l.pedal.unwrap_or(0).max(0)) / 100.0;
        if let Some(g) = &mut self.guide {
            let Some(out) = g.update(ms, steer, throttle) else {
                tracing::warn!(ms, frame, "RDNA guidance stopped");
                return false;
            };
            (steer, throttle) = out;
        }
        pad.left_x = steer;
        pad.left_y = 0.;
        let pedal = l.pedal.unwrap_or(0);
        pad.left_trigger = f32::from((-pedal).max(0)) / 100.0;
        pad.right_trigger = throttle;
        if l.pedal.is_none() {
            pad.buttons |= super::super::A;
        }
        true
    }

    pub(super) fn finished(&self) -> bool {
        self.current == self.legs.len().checked_sub(1)
    }
}

pub(super) fn driver_ready() -> bool {
    crate::vehicle::seat() == crate::vehicle::Seat::Driver
        && !crate::vehicle::is_cinematic_camera_active()
        && !crate::mousehook::refresh_ui_or_wheel_cache()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rdna_pilot_only_allows_bounded_curves() {
        assert!(Pilot::parse("drive-40_80_-90.10_0_h", 50).is_some());
        for bad in [
            "drive-01_50_10",
            "drive-1_101_60",
            "drive-1_0_101",
            "drive-1_0_-101",
            "drive-1_0_0_7",
            "drive-1_0_b",
            "drive-1_-0_h",
            "drive-1_0_h.",
            "drive-1_+0_0",
        ] {
            assert!(Pilot::parse(bad, 1).is_none(), "{bad}");
        }
        assert!(Pilot::parse("drive-1_0_h", 2).is_none());
        assert!(Pilot::parse("drive-81_0_60", 81).is_none());
        assert!(Pilot::parse(&format!("drive-{}", ["1_0_1"; 65].join(".")), 65).is_none());
    }

    #[test]
    fn rdna_pilot_tracks_edges_and_never_holds_both_pedals() {
        let mut p = Pilot::parse("drive-6_75_-50.2_0_h.4_-10_60", 12).unwrap();
        let mut pad = PadState::default();
        assert!(p.apply(&mut pad, Duration::from_millis(299), 2, 12));
        assert_eq!(
            pad,
            PadState {
                left_trigger: 0.5,
                left_x: 0.75,
                ..Default::default()
            }
        );
        assert!(!p.finished());
        pad = PadState::default();
        assert!(p.apply(&mut pad, Duration::from_millis(300), 2, 13));
        assert_eq!(
            pad,
            PadState {
                buttons: super::super::super::A,
                ..Default::default()
            }
        );
        pad = PadState::default();
        assert!(p.apply(&mut pad, Duration::from_millis(400), 2, 16));
        assert_eq!(
            pad,
            PadState {
                right_trigger: 0.6,
                left_x: -0.1,
                ..Default::default()
            }
        );
        assert!(p.finished());
        assert!(!p.apply(&mut pad, Duration::from_millis(600), 2, 21));
    }

    #[test]
    fn rdna_pilot_stops_instead_of_skipping_a_leg() {
        let mut p = Pilot::parse("drive-2_0_0.1_0_h.10_0_90", 13).unwrap();
        let mut pad = PadState::default();
        assert!(p.apply(&mut pad, Duration::ZERO, 1, 100));
        assert!(!p.apply(&mut pad, Duration::from_millis(151), 1, 104));
        assert_eq!(pad, PadState::default());
        assert!(!p.finished());
    }
}
