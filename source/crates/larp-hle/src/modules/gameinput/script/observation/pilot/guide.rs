// SPDX-License-Identifier: GPL-3.0-or-later
//! Optional camera feedback for a single QA driving cue. The reference is
//! made from the private calibration recording, relative to the seated view.
//! Do not drive from a guessed path, a stale projection or an expired input.
use std::{collections::VecDeque, time::Duration};

type Point = [f32; 2];
fn sub(a: Point, b: Point) -> Point {
    [a[0] - b[0], a[1] - b[1]]
}
fn len(v: Point) -> f32 {
    v[0].hypot(v[1])
}
fn dot(a: Point, b: Point) -> f32 {
    a[0] * b[0] + a[1] * b[1]
}
fn right(v: Point) -> Point {
    [v[1], -v[0]]
}
fn heading(a: Point, b: Point) -> f32 {
    dot(right(a), b).atan2(dot(a, b)).to_degrees()
}

const STEP: u64 = 100;
const MAX_AGE: Duration = Duration::from_millis(180);
const LEAD: u64 = 1000;

pub(super) struct Guide {
    reference: Vec<Point>,
    yaw_gain: f32,
    side_gain: f32,
    speed_gain: f32,
    dead: f32,
    origin: Option<(u64, Point)>,
    last: u64,
    recent: VecDeque<(u64, Point)>,
    turn: f32,
    gas: f32,
    next_report: u64,
}

impl Guide {
    // Format: exact pilot cue | four bounded gains | 601 fixed-rate
    // relative observations in 0.01 camera units. No script or I/O here.
    pub(super) fn parse(raw: &str, cue: &str, ticks: u64) -> Option<Self> {
        if raw.len() > 11000 || ticks != 1220 {
            return None;
        }
        let (name, data) = raw.split_once('|')?;
        if name != cue {
            return None;
        }
        let (gains, points) = data.split_once('|')?;
        let mut gain = gains.split(',');
        let mut read = |max: u8| {
            gain.next()?
                .parse::<u8>()
                .ok()
                .filter(|n| *n <= max)
                .map(f32::from)
        };
        let yaw_gain = read(40)? / 1000.;
        let side_gain = read(25)? / 100.;
        let speed_gain = read(15)? / 100.;
        let dead = read(30)? / 100.;
        if gain.next().is_some() {
            return None;
        }
        let mut reference = Vec::with_capacity(601);
        for word in points.split(';') {
            let (a, b) = word.split_once(',')?;
            let p = [
                f32::from(a.parse::<i16>().ok()?) / 100.,
                f32::from(b.parse::<i16>().ok()?) / 100.,
            ];
            if reference.len() >= 601
                || len(sub(p, reference.last().copied().unwrap_or([0., 0.]))) > 1.8
            {
                return None;
            }
            reference.push(p);
        }
        if reference.len() != 601 || reference[0] != [0., 0.] {
            return None;
        }
        Some(Self {
            reference,
            yaw_gain,
            side_gain,
            speed_gain,
            dead,
            origin: None,
            last: 0,
            recent: VecDeque::with_capacity(24),
            turn: 0.,
            gas: 0.,
            next_report: 0,
        })
    }

    fn target(&self, ms: u64) -> Point {
        let t = ms.saturating_sub(LEAD).min(60000);
        let i = (t / STEP) as usize;
        let a = self.reference[i];
        let d = sub(self.reference[(i + 1).min(600)], a);
        let f = (t % STEP) as f32 / STEP as f32;
        [a[0] + f * d[0], a[1] + f * d[1]]
    }

    fn observe(&mut self, ms: u64, seq: u64, epoch: u64, position: Point) -> Option<f32> {
        let (first, start) = *self.origin.get_or_insert((epoch, position));
        if first != epoch || seq <= self.last {
            return None;
        }
        self.last = seq;
        let xy = sub(position, start);
        let error = sub(self.target(ms), xy);
        let distance = len(error);
        if !distance.is_finite() || distance > 9. {
            tracing::warn!(ms, distance, "RDNA guidance outside corridor");
            return None;
        }
        if let Some(&(t, p)) = self.recent.back() {
            if ms < t || ms - t > 240 || len(sub(p, xy)) > 2.5 {
                return None;
            }
        }
        self.recent.push_back((ms, xy));
        while self.recent.get(1).is_some_and(|v| v.0 + 280 <= ms) || self.recent.len() > 48 {
            self.recent.pop_front();
        }
        let &(t, p) = self.recent.front()?;
        let path = sub(self.target(ms), self.target(t));
        let travel = sub(xy, p);
        let along = len(path);
        let seen = len(travel);
        let time = ms.saturating_sub(LEAD);
        // Record residual yaw just before the first left ends. The actual
        // velocity turns before the visual chase camera finishes rotating.
        if time < 12500 {
            return Some(distance);
        }
        if ms - t >= 180 && along > 0.37 && seen > 0.28 {
            let forward = [path[0] / along, path[1] / along];
            let yaw = heading(travel, forward);
            let side = dot(error, right(forward));
            let lag = dot(error, forward);
            let dv = (along - seen) * 1000. / (ms - t) as f32;
            // Saturate the changes. Keep turn sign and pedal type in the
            // original braking, parking and reverse legs unmodified.
            let aim = (self.yaw_gain * yaw + self.side_gain * side).clamp(-0.48, 0.48);
            let accel = (self.speed_gain * (lag + 0.55 * dv)).clamp(-0.14, 0.14);
            self.turn += 0.33 * (aim - self.turn);
            self.gas += 0.25 * (accel - self.gas);
        } else {
            self.gas *= 0.88;
        }
        Some(distance)
    }

    fn apply(&self, ms: u64, steer: f32, throttle: f32) -> (f32, f32) {
        let t = ms.saturating_sub(LEAD);
        if throttle <= 0. || t < 15050 {
            return (steer, throttle);
        }
        // Keep the tight second left open-loop. Preserve the direction of
        // any nonzero scripted turn, with bounded trim on curved legs.
        if (43100..47500).contains(&t) {
            return (steer, throttle);
        }
        let gas = (throttle + self.gas).clamp(0.20, 0.82);
        let wheel = if steer.abs() > 0.01 {
            steer + self.turn.clamp(-0.32, 0.32)
        } else if self.turn.abs() > 0.02 {
            self.turn + self.turn.signum() * self.dead
        } else {
            0.
        };
        (wheel.clamp(-1., 1.), gas)
    }

    pub(super) fn update(&mut self, ms: u64, steer: f32, throttle: f32) -> Option<(f32, f32)> {
        let (seq, epoch, stamp, xy) = larp_gpu::rdna_qa_view()?;
        let age = stamp.elapsed();
        if age > MAX_AGE || seq < self.last {
            return None;
        }
        if seq > self.last {
            let sample_ms = ms.saturating_sub(age.as_millis() as u64);
            let distance = self.observe(sample_ms, seq, epoch, xy)?;
            if ms >= self.next_report {
                let (w, g) = self.apply(ms, steer, throttle);
                let cm = (distance * 100.).round() as u32;
                let turn = (w * 100.).round() as i32;
                let gas = (g * 100.).round() as i32;
                tracing::info!(ms, seq, cm, turn, gas, "RDNA guidance");
                self.next_report += 250;
            }
        }
        Some(self.apply(ms, steer, throttle))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture() -> String {
        let rows = (0..=600)
            .map(|i| format!("{},0", i * 20))
            .collect::<Vec<_>>();
        format!("drive|18,10,6,13|{}", rows.join(";"))
    }
    #[test]
    fn rdna_guide_requires_its_exact_cue_gains_and_full_reference() {
        let s = fixture();
        assert!(Guide::parse(&s, "drive", 1220).is_some());
        assert!(Guide::parse(&s, "other", 1220).is_none());
        assert!(Guide::parse(&s, "drive", 1200).is_none());
        for bad in [
            s.replace("|18,", "|41,"),
            s.replace("|0,0;", "|0,1;"),
            s.replace(";100,", ";900,"),
            s.replace(";20,0;", ";"),
        ] {
            assert!(Guide::parse(&bad, "drive", 1220).is_none());
        }
    }
    #[test]
    fn rdna_guide_rejects_a_reset_gap_or_departure() {
        let mut g = Guide::parse(&fixture(), "drive", 1220).unwrap();
        g.observe(0, 1, 20, [1., 2.]).unwrap();
        assert!(g.observe(40, 2, 21, [1., 2.]).is_none());
        assert!(g.observe(40, 1, 20, [1., 2.]).is_none());
        assert!(g.observe(301, 3, 20, [1., 2.]).is_none());
        assert!(g.observe(80, 4, 20, [1., -12.]).is_none());
    }
    #[test]
    fn rdna_guide_corrects_lateral_and_speed_errors_only_on_forward_legs() {
        for sign in [-1., 1.] {
            let mut g = Guide::parse(&fixture(), "drive", 1220).unwrap();
            for i in 0..=400 {
                let ms = i * 50;
                let mut p = g.target(ms);
                if ms >= 15500 {
                    p[1] += sign;
                    p[0] -= 1.;
                }
                g.observe(ms, i + 1, 0, p).unwrap();
            }
            let (w, t) = g.apply(20000, 0., 0.61);
            assert!(w * sign > 0.1 && (0.62..=0.75).contains(&t));
            assert_eq!(g.apply(20000, 0.55, 0.), (0.55, 0.));
            assert_eq!(g.apply(9000, -1., 0.61), (-1., 0.61));
            assert_eq!(g.apply(45000, -0.97, 0.54), (-0.97, 0.54));
        }
    }
}
