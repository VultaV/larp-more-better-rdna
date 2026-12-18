// SPDX-License-Identifier: GPL-3.0-or-later
//! Optional, one-shot anchor for the existing test pad. A first compile can
//! outlast any fixed menu delay. The QA harness verifies the image and writes
//! only the PID to a new sibling .ready file. No dynamic input commands.
use super::{A, Duration, Instant, Step, What, When};
use std::path::{Path, PathBuf};

#[derive(Debug, PartialEq)]
pub(super) enum Action {
    Wait,
    Accept,
    Cancel,
}

pub(super) struct Gate {
    cue: PathBuf,
    expires: Instant,
    next: Instant,
}

impl Gate {
    pub(super) fn arm(path: &Path, steps: &[Step]) -> Option<Self> {
        let [
            Step {
                when: When::Seconds(at),
                what: What::Press(A, hold),
            },
        ] = steps
        else {
            return None;
        };
        if !path.is_absolute()
            || !at.is_zero()
            || !(Duration::from_millis(150)..=Duration::from_millis(750)).contains(hold)
        {
            return None;
        }
        let cue = path.with_extension("ready");
        if !matches!(std::fs::symlink_metadata(&cue),Err(e) if e.kind()==std::io::ErrorKind::NotFound)
        {
            return None;
        }
        let now = Instant::now();
        Some(Self {
            cue,
            next: now,
            expires: now + Duration::from_secs(1200),
        })
    }
    pub(super) fn poll(&mut self, now: Instant, in_world: bool) -> Action {
        if in_world || now >= self.expires {
            return Action::Cancel;
        }
        if now < self.next {
            return Action::Wait;
        }
        self.next = now + Duration::from_millis(100);
        let meta = match std::fs::symlink_metadata(&self.cue) {
            Ok(m) => m,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Action::Wait,
            Err(_) => return Action::Cancel,
        };
        if !meta.is_file()
            || meta.len() > 12
            || !meta
                .modified()
                .ok()
                .and_then(|m| m.elapsed().ok())
                .is_some_and(|age| age < Duration::from_secs(2))
        {
            return Action::Cancel;
        }
        if std::fs::read_to_string(&self.cue).ok().as_deref()
            == Some(&std::process::id().to_string())
        {
            Action::Accept
        } else {
            Action::Cancel
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::parse;
    use super::*;

    fn path() -> PathBuf {
        std::env::temp_dir().join(format!(
            "rdna-player-{}-{}.txt",
            std::process::id(),
            larp_core::flight::qpc_now()
        ))
    }
    #[test]
    fn only_one_short_confirm() {
        let p = path();
        for s in [
            "0s down A",
            "0s press B 500",
            "0s press A 1000",
            "1s press A 500",
            "0s press A 400\n0s press A 500",
        ] {
            assert!(Gate::arm(&p, &parse(s).unwrap()).is_none());
        }
        assert!(Gate::arm(&p, &parse("0s press A 550").unwrap()).is_some());
    }
    #[test]
    fn rejects_stale_cue_wrong_process_and_gameplay() {
        let p = path();
        let steps = parse("0s press A 550").unwrap();
        let mut g = Gate::arm(&p, &steps).unwrap();
        assert_eq!(g.poll(g.next, true), Action::Cancel);
        assert_eq!(g.poll(g.expires, false), Action::Cancel);
        assert_eq!(g.poll(g.next, false), Action::Wait);
        std::fs::write(&g.cue, "0").unwrap();
        assert!(Gate::arm(&p, &steps).is_none());
        assert_eq!(g.poll(g.next, false), Action::Cancel);
        std::fs::remove_file(g.cue).unwrap();
    }
    #[test]
    fn accepts_fresh_local_observation() {
        let p = path();
        let mut g = Gate::arm(&p, &parse("0s press A 550").unwrap()).unwrap();
        std::fs::write(&g.cue, std::process::id().to_string()).unwrap();
        assert_eq!(g.poll(g.next, false), Action::Accept);
        std::fs::remove_file(g.cue).unwrap();
    }
}
