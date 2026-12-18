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
}

impl Upscale {
    fn record(&mut self, render: [u32; 2], output: [u32; 2]) {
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

fn qa_word(row: &Sample) -> u64 {
    let world = row.draws >= 500
        && row.sr.count == 1
        && row.sr.render == [2560, 1440]
        && row.sr.output == [3840, 2160]
        && row.fg == [0; 7];
    ((row.seq + 1) << 1) | u64::from(world)
}

pub fn rdna_qa_frame() -> Option<u64> {
    let word = QA_FRAME.load(Relaxed);
    (word & 1 == 1).then(|| (word >> 1) - 1)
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
    QA_FRAME.store(qa_word(&row), Relaxed);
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
            sr: Upscale { count: 1, render: [2560, 1440], output: [3840, 2160] },
            ..Sample::default()
        };
        assert_eq!(qa_word(&row), 3891 * 2 + 1);
        for slot in 0..row.fg.len() {
            row.fg[slot] = 1;
            assert_eq!(qa_word(&row) & 1, 0);
            row.fg[slot] = 0;
        }
        for n in [0, 2] {
            row.sr.count = n;
            assert_eq!(qa_word(&row) & 1, 0);
        }
        row.sr.count = 1;
        row.draws = 11;
        assert_eq!(qa_word(&row) & 1, 0);
        row.draws = 3100;
        row.sr.output = [1920, 1080];
        assert_eq!(qa_word(&row) & 1, 0);
        row.sr.output = [3840, 2160];
        row.sr.render = [1920, 1080];
        assert_eq!(qa_word(&row) & 1, 0);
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
