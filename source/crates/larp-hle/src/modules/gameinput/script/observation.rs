// SPDX-License-Identifier: GPL-3.0-or-later
//! A bounded observation pad for the isolated host. Optional, never sends
//! system input, never opens other applications, and does not access title
//! memory. The local controller records a fresh scene before every cue.
//! Adapted from Jjamppong 249/251. The trial 253/255 road probe is
//! independently opt-in and requires both a live trace and driver checks.
mod pilot;
use super::{Duration, Instant, PadState};
use pilot::Pilot;
use std::{
    fs,
    path::{Path, PathBuf},
};

const MAX_GAP: Duration = Duration::from_millis(250);
const SCAN: Duration = Duration::from_millis(75);

#[derive(Debug, PartialEq, Clone, Copy)]
enum Axis {
    Left,
    Right,
    Up,
    Down,
    Walk,
    Back,
    SideLeft,
    SideRight,
    Enter,
    Drive,
}

#[derive(Debug, PartialEq, Clone, Copy)]
struct Cue {
    axis: Axis,
    ms: u64,
}

#[cfg(test)]
fn parse(line: &str, pid: u32, ordinal: u32, frame: u64) -> Option<Cue> {
    request(line, pid, ordinal, frame, false).map(|(cue, _)| cue)
}

fn request(
    line: &str,
    pid: u32,
    ordinal: u32,
    frame: u64,
    road: bool,
) -> Option<(Cue, Option<Pilot>)> {
    let mut words = line.strip_suffix('\n')?.split(' ');
    if words.next()? != pid.to_string() || words.next()? != ordinal.to_string() {
        return None;
    }
    let word = words.next()?;
    let seen = word.parse::<u64>().ok()?;
    if seen.to_string() != word || frame.checked_sub(seen)? > 32 {
        return None;
    }
    let name = words.next()?;
    let (axis, max) = match name {
        "yaw-l" => (Axis::Left, 24),
        "yaw-r" => (Axis::Right, 24),
        "pitch-u" => (Axis::Up, 24),
        "pitch-d" => (Axis::Down, 24),
        "walk" => (Axis::Walk, 120),
        "back" => (Axis::Back, 30),
        "side-l" => (Axis::SideLeft, 30),
        "side-r" => (Axis::SideRight, 30),
        "enter" if road => (Axis::Enter, 7),
        n if road && n.starts_with("drive-") => (Axis::Drive, 1440),
        _ => return None,
    };
    let word = words.next()?;
    let ticks = word.parse::<u64>().ok()?;
    if ticks.to_string() != word || words.next().is_some() || !(1..=max).contains(&ticks) {
        return None;
    }
    if axis == Axis::Enter && ticks != 7 {
        return None;
    }
    let pilot = if axis == Axis::Drive {
        Some(Pilot::parse(name, ticks)?)
    } else {
        None
    };
    Some((
        Cue {
            axis,
            ms: ticks * 50,
        },
        pilot,
    ))
}

impl Cue {
    fn camera(self) -> bool {
        matches!(self.axis, Axis::Left | Axis::Right | Axis::Up | Axis::Down)
    }

    fn apply(self, pad: &mut PadState) {
        match self.axis {
            Axis::Left => pad.right_x = -0.72,
            Axis::Right => pad.right_x = 0.72,
            Axis::Up => pad.right_y = 0.72,
            Axis::Down => pad.right_y = -0.72,
            Axis::Walk => pad.left_y = 0.84,
            Axis::Back => pad.left_y = -0.72,
            Axis::SideLeft => pad.left_x = -0.72,
            Axis::SideRight => pad.left_x = 0.72,
            Axis::Enter => pad.buttons |= super::Y,
            Axis::Drive => {} // Only the driver-gated pilot can supply these.
        }
    }
}

fn idle(p: &PadState) -> bool {
    p.buttons == 0
        && p.left_trigger.abs() <= 0.05
        && p.right_trigger.abs() <= 0.05
        && [p.left_x, p.left_y, p.right_x, p.right_y]
            .iter()
            .all(|x| x.abs() <= 0.17)
}

struct Active {
    cue: Cue,
    start: Instant,
    last: Instant,
    progress: Instant,
    frame: u64,
}

#[derive(Debug, PartialEq)]
enum Status {
    Held,
    Released,
    Partial,
    Interrupted,
}

impl Active {
    // Use the same validated interval for the first poll. Logging the press
    // can cross a present. Resume live sampling on the next poll (251).
    fn poll_frame(&self, initial: bool, live: impl FnOnce() -> Option<u64>) -> Option<u64> {
        if initial { Some(self.frame) } else { live() }
    }

    fn step(&mut self, now: Instant, frame: Option<u64>, safe: bool) -> Status {
        if !safe
            || now.duration_since(self.last) > MAX_GAP
            || now.duration_since(self.progress) > MAX_GAP
        {
            return Status::Interrupted;
        }
        // Asynchronous work can straddle a present. A missing or ambiguous
        // interval releases input immediately. Never resume the old step.
        let Some(f) = frame else {
            return Status::Partial;
        };
        if f < self.frame {
            return Status::Interrupted;
        }
        if f != self.frame {
            self.frame = f;
            self.progress = now;
        }
        self.last = now;
        if now.duration_since(self.start) >= Duration::from_millis(self.cue.ms) {
            Status::Released
        } else {
            Status::Held
        }
    }
}

fn file_line(path: &Path, road: bool) -> Result<Option<String>, ()> {
    use std::io::Read;
    let limit = if road { 1024 } else { 80 };
    let meta = match fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(()),
    };
    if !meta.is_file()
        || meta.len() > limit
        || !meta
            .modified()
            .ok()
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|age| age < Duration::from_secs(2))
    {
        return Err(());
    }
    let mut line = String::new();
    let f = fs::File::open(path).map_err(|_| ())?;
    f.take(limit + 1)
        .read_to_string(&mut line)
        .map_err(|_| ())?;
    if line.len() as u64 != meta.len() {
        return Err(());
    }
    Ok(Some(line))
}

pub(super) struct Observer {
    path: PathBuf,
    stop: PathBuf,
    next: Instant,
    expires: Instant,
    ordinal: u32,
    active: Option<Active>,
    road: bool,
    entered: bool,
    pilot: Option<Pilot>,
    cancelled: bool,
}

#[cfg(windows)]
fn safe(p: &PadState) -> bool {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetForegroundWindow, GetWindowThreadProcessId,
    };
    if !idle(p) || larp_gpu::overlay::ingame::is_open() || !larp_gpu::gameplay_ready() {
        return false;
    }
    // SAFETY: query the owning PID first and check only the pressed state
    // of stop, overlay, pointer and common movement keys in our window.
    unsafe {
        let mut pid = 0;
        GetWindowThreadProcessId(GetForegroundWindow(), &mut pid);
        pid == std::process::id()
            && [
                0x1B, 0x79, 0x2D, 0x01, 0x02, 0x0D, 0x10, 0x20, 0x09, 0x25, 0x26, 0x27, 0x28, 0x41,
                0x44, 0x46, 0x53, 0x57,
            ]
            .into_iter()
            .all(|key| GetAsyncKeyState(key) >= 0)
    }
}

#[cfg(not(windows))]
fn safe(_: &PadState) -> bool {
    false
}

impl Observer {
    pub(super) fn arm(path: &Path) -> Option<Self> {
        if std::env::var("JJAM_RDNA_OBSERVE").as_deref() != Ok("1")
            || !path.is_absolute()
            || !path.ends_with("player.txt")
            || Path::new(&std::env::var_os("JJAM_RDNA_TRACE")?) != path.with_file_name("title.csv")
        {
            return None;
        }
        let stop = path.with_extension("stop");
        for f in [&stop, &path.with_extension("view1")] {
            if !matches!(fs::symlink_metadata(f),Err(e) if e.kind()==std::io::ErrorKind::NotFound) {
                return None;
            }
        }
        let now = Instant::now();
        tracing::info!("RDNA observation pad armed");
        Some(Self {
            path: path.to_owned(),
            stop,
            next: now,
            expires: now + Duration::from_secs(2400),
            ordinal: 1,
            active: None,
            road: std::env::var("JJAM_RDNA_ROAD").as_deref() == Ok("1")
                && std::env::var("JJAM_RDNA_POSE").as_deref() == Ok("1")
                && std::env::var_os("JJAM_RDNA_SR_TRACE").as_deref()
                    == Some(path.with_file_name("sr.csv").as_os_str()),
            entered: false,
            pilot: None,
            cancelled: false,
        })
    }

    fn stop(&mut self) {
        if let Some(x) = self.active.take() {
            larp_gpu::record_bench_input_activity(false, x.cue.camera());
        }
        tracing::warn!(ordinal = self.ordinal, "RDNA observation cancelled");
        self.cancelled = true;
    }

    pub(super) fn poll(&mut self, pad: &mut PadState) {
        if self.cancelled {
            return;
        }
        let now = Instant::now();
        if now >= self.expires {
            return self.stop();
        }
        let scan = now >= self.next;
        if scan {
            self.next = now + SCAN;
            if !matches!(fs::symlink_metadata(&self.stop),Err(e) if e.kind()==std::io::ErrorKind::NotFound)
            {
                return self.stop();
            }
        }
        let initial = self.active.is_none();
        if initial {
            if !scan {
                return;
            }
            let path = self.path.with_extension(format!("view{}", self.ordinal));
            let line = match file_line(&path, self.road) {
                Ok(None) => return,
                Ok(Some(line)) => line,
                Err(()) => return self.stop(),
            };
            if !safe(pad) {
                return self.stop();
            }
            let Some(frame) = larp_gpu::rdna_qa_frame() else {
                // Do not inject into an uncertain frame. This file is spent.
                tracing::warn!(ordinal = self.ordinal, "RDNA observation skipped");
                self.advance(now);
                return;
            };
            let Some((cue, pilot)) =
                request(&line, std::process::id(), self.ordinal, frame, self.road)
            else {
                return self.stop();
            };
            if (cue.axis == Axis::Enter
                && (self.entered || crate::vehicle::seat() != crate::vehicle::Seat::None))
                || (pilot.is_some() && (!self.entered || !pilot::driver_ready()))
            {
                tracing::warn!("RDNA road cue refused outside expected seat");
                return self.stop();
            }
            self.entered |= cue.axis == Axis::Enter;
            self.pilot = pilot;
            self.active = Some(Active {
                cue,
                start: now,
                last: now,
                progress: now,
                frame,
            });
            tracing::info!(ordinal=self.ordinal, axis=?cue.axis, ms=cue.ms, frame, "RDNA observation pressed");
            larp_gpu::record_bench_input_activity(cue.camera(), false);
        }
        let Some(act) = self.active.as_mut() else {
            return;
        };
        let sample = act.poll_frame(initial, || larp_gpu::rdna_qa_hold(act.frame));
        let good = safe(pad) && (self.pilot.is_none() || pilot::driver_ready());
        let outcome = act.step(now, sample, good);
        match outcome {
            Status::Held => {
                if let Some(p) = self.pilot.as_mut() {
                    if !p.apply(pad, now.duration_since(act.start), self.ordinal, act.frame) {
                        self.stop();
                    }
                } else {
                    act.cue.apply(pad);
                }
            }
            Status::Interrupted => self.stop(),
            Status::Released | Status::Partial => {
                if self
                    .pilot
                    .take()
                    .is_some_and(|p| !p.finished() || outcome == Status::Partial)
                {
                    tracing::warn!(frame = act.frame, "RDNA incomplete drive, neutral now");
                    return self.stop();
                }
                let us = now.duration_since(act.start).as_micros() as u64;
                tracing::info!(
                    ordinal = self.ordinal,
                    us,
                    frame = act.frame,
                    partial = outcome == Status::Partial,
                    "RDNA observation released"
                );
                larp_gpu::record_bench_input_activity(false, act.cue.camera());
                self.active = None;
                self.advance(now);
            }
        }
    }

    fn advance(&mut self, now: Instant) {
        self.ordinal += 1;
        self.next = now + MAX_GAP;
        if self.ordinal > 120 {
            self.cancelled = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rdna_observation_is_one_bounded_local_action() {
        let a = |s: &str| parse(s, 98, 4, 126);
        assert_eq!(
            a("98 4 123 yaw-l 5\n"),
            Some(Cue {
                axis: Axis::Left,
                ms: 250
            })
        );
        for x in [
            "97 4 123 yaw-l 5",
            "98 3 123 yaw-l 5",
            "98 4 127 walk 4",
            "98 4 93 walk 4",
            "98 4 123 yaw-l 0",
            "98 4 123 yaw-l 25",
            "98 4 123 walk 121",
            "98 4 123 back 31",
            "98 4 123 side-l 31",
            "98 4 123 side-r 31",
            "98 4 123 enter 7",
            "98 4 123 enter 6",
            "98 4 123 A 6",
            "98 4 123 go 3",
            "98 4 123 yaw-r 5 extra",
            "98 4 123 yaw-l 5\n98 5 124 walk 8",
            "98 4 123 pitch-u -1",
        ] {
            assert!(a(&format!("{x}\n")).is_none(), "{x}");
        }
    }

    #[test]
    fn rdna_observation_releases_and_does_not_extend_on_stall() {
        let now = Instant::now();
        let at = |ms| now + Duration::from_millis(ms);
        let start = || Active {
            cue: Cue {
                axis: Axis::Up,
                ms: 350,
            },
            start: now,
            last: now,
            progress: now,
            frame: 12,
        };
        let mut a = start();
        assert_eq!(a.step(at(200), Some(16), true), Status::Held);
        assert_eq!(a.step(at(350), Some(21), true), Status::Released);
        assert_eq!(start().step(at(20), Some(14), false), Status::Interrupted);
        assert_eq!(start().step(at(20), None, true), Status::Partial);
        assert_eq!(start().step(at(20), None, false), Status::Interrupted);
        assert_eq!(start().step(at(20), Some(11), true), Status::Interrupted);
        assert_eq!(start().step(at(260), None, true), Status::Interrupted);
        assert_eq!(
            start().poll_frame(true, || panic!("second token read")),
            Some(12)
        );
        assert_eq!(start().poll_frame(false, || Some(13)), Some(13));
        assert_eq!(start().step(at(400), Some(16), true), Status::Interrupted);
        let mut b = start();
        assert_eq!(b.step(at(200), Some(12), true), Status::Held);
        assert_eq!(b.step(at(280), Some(12), true), Status::Interrupted);
    }

    #[test]
    fn rdna_observation_walking_never_presses_a_button() {
        for (name, ticks, x, y) in [
            ("walk", 120, 0., 0.84),
            ("back", 30, 0., -0.72),
            ("side-l", 30, -0.72, 0.),
            ("side-r", 30, 0.72, 0.),
        ] {
            let mut pad = PadState::default();
            let step = parse(&format!("11 7 18 {name} {ticks}\n"), 11, 7, 19).unwrap();
            assert_eq!(step.ms, ticks * 50);
            step.apply(&mut pad);
            assert_eq!(
                pad,
                PadState {
                    left_x: x,
                    left_y: y,
                    ..Default::default()
                }
            );
        }
    }

    #[test]
    fn rdna_observation_only_moves_the_requested_control() {
        let mut pad = PadState::default();
        assert!(idle(&pad));
        Cue {
            axis: Axis::Right,
            ms: 200,
        }
        .apply(&mut pad);
        assert_eq!(
            pad,
            PadState {
                right_x: 0.72,
                ..Default::default()
            }
        );
        assert!(!idle(&pad));
        assert!(!idle(&PadState {
            buttons: super::super::A,
            ..Default::default()
        }));
        assert!(!idle(&PadState {
            left_x: f32::NAN,
            ..Default::default()
        }));
        assert!(!idle(&PadState {
            right_trigger: 0.08,
            ..Default::default()
        }));
    }

    #[test]
    fn rdna_observation_file_is_optional_and_bounded() {
        let path = std::env::temp_dir().join(format!(
            "rdna-obs-{}-{}.cue",
            std::process::id(),
            larp_core::flight::qpc_now()
        ));
        assert_eq!(file_line(&path, false), Ok(None));
        fs::write(&path, "123 1 4 walk 4\n").unwrap();
        assert_eq!(
            file_line(&path, false),
            Ok(Some("123 1 4 walk 4\n".to_owned()))
        );
        fs::write(&path, [b'x'; 100]).unwrap();
        assert!(file_line(&path, false).is_err());
        fs::write(&path, [b'x'; 1025]).unwrap();
        assert!(file_line(&path, true).is_err());
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn rdna_road_controls_require_separate_enable_and_bounded_request() {
        let drive = "98 4 123 drive-10_0_50.12_0_h 22\n";
        assert!(request(drive, 98, 4, 126, false).is_none());
        assert!(request(drive, 98, 4, 126, true).unwrap().1.is_some());
        assert!(request("98 4 123 enter 6\n", 98, 4, 126, true).is_none());
        assert_eq!(
            request("98 4 123 enter 7\n", 98, 4, 126, true)
                .unwrap()
                .0
                .axis,
            Axis::Enter
        );
        assert!(request("98 4 123 drive-10_0_50 9\n", 98, 4, 126, true).is_none());
    }
}
