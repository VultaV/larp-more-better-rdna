// SPDX-License-Identifier: GPL-3.0-or-later
//! Jjamppong RDNA. Title-present intervals, not generated or displayed frames.
//! The counters span host observation windows. Async command recording can
//! straddle a present. Never infer GPU completion or a pixel defect from them.
use std::{
    fs::File,
    io::{self, BufWriter, Write},
    path::Path,
    sync::{
        Mutex, OnceLock,
        atomic::{AtomicU64, Ordering::Relaxed},
        mpsc::{self, SyncSender},
    },
};

const HEADER: &str = "schema,pid,seq,qpc,hz,interval_us,draws,pso_us,fg_asked,fg_running,xe_asked,xe_present,xe_each,sl_live,proxy_ready,fsr_ok,in_w,in_h,out_w,out_h,tiles_d,tiles_i,tv_d,tv_i,lights_d,lights_i,transmission_d,transmission_i,temporal_d,temporal_i";

#[derive(Default)]
struct Upscale {
    count: u64,
    render: [u32; 2],
    output: [u32; 2],
    mixed: bool,
}

impl Upscale {
    fn record(&mut self, render: [u32; 2], output: [u32; 2]) {
        self.mixed |= self.count != 0 && (render != self.render || output != self.output);
        self.count += 1;
        self.render = render;
        self.output = output;
    }
}

// CPU dispatch sites for the water-related compute stages documented in
// larp-shader/src/emit/by_hash/code.rs. Count a split command once.
fn stage(hash: &str) -> Option<usize> {
    Some(match hash {
        "1aa247ed3653b616" => 0, // tile list
        "5dc3b25986622949" => 1, // TV_Tiled
        "6f225b641c5b0708" => 2, // TV_Tiled_LocalLights
        "6871d6e4b3ac9a10" => 3, // TransmissionVolumetrics
        "9a33a94e28209a2f" => 4, // TemporalResolve2_Water
        _ => return None,
    })
}

#[derive(Default)]
struct Pending {
    seq: AtomicU64,
    sr: Mutex<Upscale>,
    counts: [AtomicU64; 10],
}

impl Pending {
    fn record(&self, stage: usize, indirect: bool) {
        self.counts[stage * 2 + usize::from(indirect)].fetch_add(1, Relaxed);
    }

    fn take(&self) -> Sample {
        Sample {
            seq: self.seq.fetch_add(1, Relaxed),
            sr: std::mem::take(&mut *self.sr.lock().unwrap_or_else(|e| e.into_inner())),
            counts: std::array::from_fn(|i| self.counts[i].swap(0, Relaxed)),
            ..Default::default()
        }
    }
}

#[derive(Default)]
struct Sample {
    seq: u64,
    qpc: u64,
    us: u32,
    draws: u64,
    pso: u64,
    fg: [u32; 7],
    sr: Upscale,
    counts: [u64; 10],
}

impl Sample {
    fn write(&self, out: &mut impl Write, pid: u32, hz: u64) -> io::Result<()> {
        write!(
            out,
            "1,{pid},{},{},{hz},{},{},{}",
            self.seq, self.qpc, self.us, self.draws, self.pso
        )?;
        for v in self.fg {
            write!(out, ",{v}")?;
        }
        write!(out, ",{}", self.sr.count)?;
        for v in self.sr.render.into_iter().chain(self.sr.output) {
            write!(out, ",{v}")?;
        }
        for v in self.counts {
            write!(out, ",{v}")?;
        }
        writeln!(out)
    }
}

struct Trace {
    pending: Pending,
    tx: SyncSender<Sample>,
}

fn create(path: &Path) -> io::Result<File> {
    if !path.is_absolute() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "absolute trace path required",
        ));
    }
    let mut file = File::create_new(path)?;
    writeln!(file, "{HEADER}")?;
    Ok(file)
}

fn start(path: &Path) -> io::Result<Trace> {
    let file = create(path)?;
    let (tx, rx) = mpsc::sync_channel::<Sample>(256);
    std::thread::Builder::new()
        .name("rdna-trace".into())
        .spawn(move || {
            let mut out = BufWriter::new(file);
            let pid = std::process::id();
            let hz = larp_core::flight::qpc_freq();
            for row in rx {
                if let Err(e) = row.write(&mut out, pid, hz).and_then(|_| out.flush()) {
                    tracing::warn!(error = %e, "RDNA trace write stopped");
                    break;
                }
            }
        })?;
    Ok(Trace {
        pending: Pending::default(),
        tx,
    })
}

static TRACE: OnceLock<Option<Trace>> = OnceLock::new();

// Only the opt-in observer reads this token. A valid title interval is a
// prerequisite for a cue, never proof of the current scene or display rate.
static QA_FRAME: AtomicU64 = AtomicU64::new(0);

// The producer can record 2 dispatches between adjacent presents then 0.
// Only the QA stick uses this short history. Never change the trace or
// infer display cadence. Each nibble records eligibility, load and count.
const VALID: u64 = 8;
const LOADED: u64 = 4;
const STRICT: u64 = VALID | LOADED | 1;

fn qa_interval(row: &Sample) -> u64 {
    let dims = match row.sr.count {
        0 => row.sr.render == [0; 2] && row.sr.output == [0; 2],
        1 | 2 => row.sr.render == [2560, 1440] && row.sr.output == [3840, 2160],
        _ => false,
    };
    if !dims || row.sr.mixed || row.fg != [0; 7] || !(1..=100_000).contains(&row.us) {
        return 0;
    }
    VALID | (u64::from(row.draws >= 500) * LOADED) | row.sr.count
}

// One atomic publication keeps the sequence, contiguous hold length and two
// latest intervals together. Dropped evidence breaks the entire hold, even
// if an input poll missed the bad interval. No history across windows.
fn qa_token(old: u64, row: &Sample) -> u64 {
    let prior = if old >> 24 == row.seq { old } else { 0 };
    let a = (prior >> 4) & 15;
    let b = prior & 15;
    let c = qa_interval(row);
    let recent = (b & 3) + (c & 3);
    let ok = a & b & c & VALID != 0
        && (b | c) & LOADED != 0
        && (1..=3).contains(&recent)
        && (2..=4).contains(&((a & 3) + recent));
    let streak = if ok {
        ((prior >> 8) as u16).saturating_add(1)
    } else {
        0
    };
    ((row.seq + 1) << 24) | (u64::from(streak) << 8) | (b << 4) | c
}

fn qa_observed(word: u64, last: Option<u64>) -> Option<u64> {
    let seq = (word >> 24).checked_sub(1)?;
    let streak = (word >> 8) & 0xffff;
    match last {
        None if word & 15 == STRICT && streak > 0 => Some(seq),
        Some(frame) if seq.checked_sub(frame)? < streak => Some(seq),
        _ => None,
    }
}

pub fn rdna_qa_frame() -> Option<u64> {
    qa_observed(QA_FRAME.load(Relaxed), None)
}

pub fn rdna_qa_hold(last: u64) -> Option<u64> {
    qa_observed(QA_FRAME.load(Relaxed), Some(last))
}

fn trace() -> Option<&'static Trace> {
    TRACE
        .get_or_init(|| {
            let path = std::env::var_os("JJAM_RDNA_TRACE")?;
            start(Path::new(&path))
                .map_err(|e| {
                    tracing::warn!(error = %e, "RDNA trace disabled");
                })
                .ok()
        })
        .as_ref()
}

#[inline]
pub(super) fn compute<'a>(indirect: bool, hash: impl FnOnce() -> Option<&'a str>) {
    // No string lookup when disabled. Collection begins at first FSR/present.
    if let Some(Some(t)) = TRACE.get() {
        if let Some(i) = hash().and_then(stage) {
            t.pending.record(i, indirect);
        }
    }
}

pub(super) fn fsr_ok(render: [u32; 2], output: [u32; 2]) {
    if let Some(t) = trace() {
        t.pending
            .sr
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .record(render, output);
    }
}

pub(super) fn present(qpc: u64, us: u32, draws: u64, pso: u64) {
    let Some(t) = trace() else { return };
    let row = Sample {
        qpc,
        us,
        draws,
        pso,
        fg: [
            crate::dlssfg::asked_count(),
            crate::dlssfg::running().is_some() as u32,
            crate::xefg::on() as u32,
            crate::xefg::presents() as u32,
            crate::xefg::shown_each(),
            crate::slfg::live() as u32,
            crate::skodar::ready() as u32,
        ],
        ..t.pending.take()
    };
    // Never wait for file I/O here. Gaps in the sequence invalidate a window.
    QA_FRAME.store(qa_token(QA_FRAME.load(Relaxed), &row), Relaxed);
    let _ = t.tx.try_send(row);
    crate::rdna_sr::meter(qpc);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rdna_qa_pad_requires_traced_world_and_unique_upscaler() {
        let mut row = Sample {
            seq: 3890,
            draws: 1500,
            us: 33_300,
            sr: Upscale {
                count: 1,
                render: [2560, 1440],
                output: [3840, 2160],
                mixed: false,
            },
            ..Sample::default()
        };
        let starts = |s: &Sample| qa_interval(s) == STRICT;
        assert!(starts(&row));
        for slot in 0..row.fg.len() {
            row.fg[slot] = 1;
            assert!(!starts(&row));
            row.fg[slot] = 0;
        }
        for n in [0, 2] {
            row.sr.count = n;
            assert!(!starts(&row));
        }
        row.sr.count = 1;
        row.draws = 11;
        assert!(!starts(&row));
        row.draws = 3100;
        row.sr.output = [1920, 1080];
        assert!(!starts(&row));
        row.sr.output = [3840, 2160];
        row.sr.render = [1920, 1080];
        assert!(!starts(&row));
    }

    #[test]
    fn rdna_qa_pairs_are_not_new_presses_and_do_not_extend_the_deadline() {
        let mut token = 0;
        for (i, n) in [1, 1, 1, 2, 0, 1, 2, 0, 1].into_iter().enumerate() {
            let row = qa_sample(i as u64, n);
            token = qa_token(token, &row);
            let seq = i as u64;
            assert_eq!(qa_observed(token, None), (n == 1 && i >= 2).then_some(seq));
            if i >= 2 {
                assert_eq!(qa_observed(token, Some(2)), Some(seq));
            }
        }
        assert_eq!(qa_observed(token, Some(9)), None);
        assert_eq!(qa_observed(0, None), None);
    }

    fn qa_sample(seq: u64, count: u64) -> Sample {
        let mut row = Sample {
            seq,
            us: 32_000,
            draws: if count > 0 { 1000 } else { 33 },
            ..Sample::default()
        };
        for _ in 0..count {
            row.sr.record([2560, 1440], [3840, 2160]);
        }
        row
    }

    #[test]
    fn rdna_qa_gaps_and_invalid_content_stop_across_missed_polls() {
        let ok = (0..3).fold(0, |t, i| qa_token(t, &qa_sample(i, 1)));
        let mut mixed = qa_sample(3, 0);
        mixed.sr.record([1920, 1080], [3840, 2160]);
        mixed.sr.record([2560, 1440], [3840, 2160]);
        let mut fg = qa_sample(3, 1);
        fg.fg[2] = 1;
        let mut stalled = qa_sample(3, 1);
        stalled.us = 100_001;
        for bad in [mixed, fg, stalled, qa_sample(3, 3), qa_sample(7, 1)] {
            let stop = qa_token(ok, &bad);
            assert_eq!(qa_observed(stop, Some(2)), None);
            let recovered = (1..5).fold(stop, |t, i| qa_token(t, &qa_sample(i + bad.seq, 1)));
            assert_eq!(qa_observed(recovered, Some(2)), None);
            assert_eq!(qa_observed(recovered, None), Some(bad.seq + 4));
        }
        for counts in [[0, 0], [2, 2]] {
            let t = qa_token(
                qa_token(ok, &qa_sample(3, counts[0])),
                &qa_sample(4, counts[1]),
            );
            assert_eq!(qa_observed(t, Some(2)), None);
        }
        let mut light = qa_sample(3, 1);
        light.draws = 11;
        let t = qa_token(ok, &light);
        light.seq += 1;
        assert_eq!(qa_observed(qa_token(t, &light), Some(2)), None);
    }

    #[test]
    fn rdna_qa_window_exhaustive_dispatch_counts() {
        for a in 0..=3 {
            for b in 0..=3 {
                for c in 0..=3 {
                    let t = [1, 1, 1, a, b, c]
                        .into_iter()
                        .enumerate()
                        .fold(0, |v, (i, n)| qa_token(v, &qa_sample(i as u64, n)));
                    let expected = a <= 2
                        && b <= 2
                        && c <= 2
                        && (1..=3).contains(&(b + c))
                        && (2..=4).contains(&(a + b + c));
                    assert_eq!(qa_observed(t, Some(5)).is_some(), expected, "{a} {b} {c}");
                }
            }
        }
    }

    #[test]
    fn isolates_direct_and_indirect_and_clears_each_window() {
        let p = Pending::default();
        assert_eq!(stage("6f225b641c5b0708"), Some(2));
        assert_eq!(stage("1aa247ed3653b616x"), None);
        p.record(stage("1aa247ed3653b616").unwrap(), false);
        p.record(stage("9a33a94e28209a2f").unwrap(), true);
        let a = p.take();
        assert_eq!(a.counts, [1, 0, 0, 0, 0, 0, 0, 0, 0, 1]);
        let b = p.take();
        assert_eq!(b.seq, a.seq + 1);
        assert_eq!(b.counts, [0; 10]);
    }

    #[test]
    fn reports_multiple_evaluations_and_never_reuses_a_stale_size() {
        let p = Pending::default();
        for _ in 0..2 {
            p.sr.lock().unwrap().record([2560, 1440], [3840, 2160]);
        }
        let mut buf = vec![];
        p.take().write(&mut buf, 123, 10_000_000).unwrap();
        let line = std::str::from_utf8(&buf).unwrap().trim();
        let columns: Vec<_> = line.split(',').collect();
        assert_eq!(columns.len(), HEADER.split(',').count());
        assert_eq!(&columns[15..20], &["2", "2560", "1440", "3840", "2160"]);
        let b = p.take();
        assert_eq!(b.sr.count, 0);
        assert_eq!(b.sr.render, [0, 0]);
        assert_eq!(b.sr.output, [0, 0]);
    }

    #[test]
    fn trace_never_replaces_a_file() {
        assert_eq!(
            create(Path::new("relative.csv")).unwrap_err().kind(),
            io::ErrorKind::InvalidInput
        );
        let path = std::env::temp_dir().join(format!(
            "rdna-{}-{}.csv",
            std::process::id(),
            larp_core::flight::qpc_now()
        ));
        drop(create(&path).unwrap());
        assert_eq!(
            create(&path).unwrap_err().kind(),
            io::ErrorKind::AlreadyExists
        );
        assert_eq!(std::fs::read_to_string(&path).unwrap().trim(), HEADER);
        std::fs::remove_file(path).unwrap();
    }
}
