// SPDX-License-Identifier: GPL-3.0-or-later
//! Optional native Radeon readback of swap-chain statistics. One sample
//! after a plain title Present. No extra swap-chain reference or wait.
//! A proxy can omit or re-map these counters. Never infer individual
//! generated-frame timestamps or input latency from SyncQPCTime.
use super::{DXGI_FRAME_STATISTICS, IDXGISwapChain3, on_wine};
use larp_core::flight::{qpc_freq, qpc_now};
use std::{
    fs::File,
    io::{self, BufWriter, Write},
    path::Path,
    sync::{
        OnceLock,
        atomic::{AtomicU64, Ordering::Relaxed},
        mpsc::{SyncSender, sync_channel},
    },
};

const HEADER: &str = "schema,pid,hz,chain,seq,start_qpc,end_qpc,stats_hr,last_hr,last_call,present,refresh,sync_refresh,sync_qpc";
struct Row {
    chain: u64,
    seq: u64,
    start: u64,
    end: u64,
    stats_hr: i32,
    last_hr: i32,
    last_call: u32,
    stats: DXGI_FRAME_STATISTICS,
}

impl Row {
    fn write(&self, to: &mut impl Write, pid: u32, hz: u64) -> io::Result<()> {
        let s = &self.stats;
        writeln!(
            to,
            "1,{pid},{hz},{},{},{},{},{},{},{},{},{},{},{}",
            self.chain,
            self.seq,
            self.start,
            self.end,
            self.stats_hr,
            self.last_hr,
            self.last_call,
            s.PresentCount,
            s.PresentRefreshCount,
            s.SyncRefreshCount,
            s.SyncQPCTime
        )
    }
}

fn open(path: &Path) -> io::Result<SyncSender<Row>> {
    if !path.is_absolute() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "absolute path required",
        ));
    }
    let mut file = File::create_new(path)?;
    writeln!(file, "{HEADER}")?;
    let (tx, rx) = sync_channel::<Row>(256);
    std::thread::Builder::new()
        .name("rdna-display".into())
        .spawn(move || {
            let mut out = BufWriter::new(file);
            let pid = std::process::id();
            let hz = qpc_freq();
            for row in rx {
                if let Err(e) = row.write(&mut out, pid, hz).and_then(|()| out.flush()) {
                    tracing::warn!(error=%e, "RDNA display trace stopped");
                    break;
                }
            }
        })?;
    Ok(tx)
}

pub(super) struct Probe {
    tx: &'static SyncSender<Row>,
    chain: u64,
    seq: u64,
}

impl Probe {
    pub(super) fn create() -> Option<Self> {
        static SINK: OnceLock<Option<SyncSender<Row>>> = OnceLock::new();
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let tx = SINK
            .get_or_init(|| {
                let path = std::env::var_os("JJAM_RDNA_DISPLAY")?;
                if !larp_shader::emit::host_is_amd() || on_wine() {
                    return None;
                }
                open(Path::new(&path))
                    .map_err(|e| tracing::warn!(error=%e,"RDNA display trace disabled"))
                    .ok()
            })
            .as_ref()?;
        Some(Self {
            tx,
            chain: NEXT.fetch_add(1, Relaxed),
            seq: 0,
        })
    }

    pub(super) fn sample(&mut self, chain: &IDXGISwapChain3) {
        self.seq += 1;
        let start = qpc_now();
        let mut stats = DXGI_FRAME_STATISTICS::default();
        // SAFETY: read-only queries on the presenting thread's live chain.
        let current = unsafe { chain.GetFrameStatistics(&mut stats) };
        let last = unsafe { chain.GetLastPresentCount() };
        let end = qpc_now();
        if current.is_err() {
            stats = DXGI_FRAME_STATISTICS::default();
        }
        let row = Row {
            chain: self.chain,
            seq: self.seq,
            start,
            end,
            stats_hr: current.err().map_or(0, |e| e.code().0),
            last_hr: last.as_ref().err().map_or(0, |e| e.code().0),
            last_call: last.unwrap_or_default(),
            stats,
        };
        // A lost row is a sequence gap. The reader rejects that window.
        let _ = self.tx.try_send(row);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rdna_display_keeps_calls_separate_from_display_and_disjoint_samples() {
        assert!(open(Path::new("relative.csv")).is_err());
        let mut row = Row {
            chain: 2,
            seq: 1,
            start: 100,
            end: 103,
            stats_hr: 0,
            last_hr: 0,
            last_call: 65,
            stats: DXGI_FRAME_STATISTICS {
                PresentCount: 60,
                PresentRefreshCount: 82,
                SyncRefreshCount: 83,
                SyncQPCTime: 96,
                ..Default::default()
            },
        };
        let mut data = Vec::new();
        row.write(&mut data, 7, 1000).unwrap();
        row.stats_hr = -1;
        row.stats = DXGI_FRAME_STATISTICS::default();
        row.write(&mut data, 7, 1000).unwrap();
        let lines = String::from_utf8(data).unwrap();
        assert!(
            lines
                .lines()
                .all(|s| s.split(',').count() == HEADER.split(',').count())
        );
        assert_eq!(
            lines,
            "1,7,1000,2,1,100,103,0,0,65,60,82,83,96\n1,7,1000,2,1,100,103,-1,0,65,0,0,0,0\n"
        );
    }
}
