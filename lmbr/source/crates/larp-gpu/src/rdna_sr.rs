// SPDX-License-Identifier: GPL-3.0-or-later
//! Optional CPU ordering trace. Does not control, identify or time GPU completion.
mod pose;
pub use pose::rdna_qa_view;
use std::{
    fs::File,
    io::{self, BufWriter, Write},
    path::Path,
    sync::{
        Mutex, OnceLock,
        mpsc::{self, SyncSender},
    },
};

const HEADER: &str = "schema,pid,hz,seq,qpc,tid,frame,event,id";
struct Row {
    seq: u64,
    qpc: u64,
    tid: u32,
    frame: u64,
    event: &'static str,
    id: u64,
    pose: Option<pose::Sample>,
}
struct Trace {
    seq: Mutex<u64>,
    tx: SyncSender<Row>,
}
impl Trace {
    fn emit(&self, event: &'static str, id: Option<u64>) -> u64 {
        self.emit_pose(event, id, None)
    }
    fn emit_pose(&self, event: &'static str, id: Option<u64>, pose: Option<pose::Sample>) -> u64 {
        // Serialize only reading the clock and enqueueing a small row. Never
        // hold this mutex over either external call, a file write or a wait.
        let mut seq = self.seq.lock().unwrap_or_else(|e| e.into_inner());
        *seq += 1;
        let qpc = larp_core::flight::qpc_now();
        let id = id.unwrap_or(*seq);
        if let Some(sample) = &pose {
            sample.publish(*seq);
        }
        // SAFETY: returns a number for the calling thread, no pointer inputs.
        let tid = unsafe { windows::Win32::System::Threading::GetCurrentThreadId() };
        let _ = self.tx.try_send(Row {
            seq: *seq,
            qpc,
            tid,
            frame: crate::frame::current(),
            event,
            id,
            pose,
        });
        id
    }
}
fn create(path: &Path) -> io::Result<File> {
    if !path.is_absolute() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "absolute SR trace path required",
        ));
    }
    let mut file = File::create_new(path)?;
    writeln!(file, "{HEADER}")?;
    Ok(file)
}
fn start(path: &Path) -> io::Result<Trace> {
    let file = create(path)?;
    let mut poses = pose::open(path);
    let (tx, rx) = mpsc::sync_channel::<Row>(1024);
    std::thread::Builder::new()
        .name("rdna-sr-trace".into())
        .spawn(move || {
            let mut out = BufWriter::new(file);
            let pid = std::process::id();
            let hz = larp_core::flight::qpc_freq();
            for Row {
                seq,
                qpc,
                tid,
                frame,
                event,
                id,
                pose,
            } in rx
            {
                if let (Some(sample), Some(sink)) = (pose, poses.as_mut())
                    && let Err(e) = sample.write(sink, pid, seq, qpc, id)
                {
                    tracing::warn!(error=%e, "RDNA camera trace write stopped");
                    poses = None;
                }
                let result = writeln!(out, "1,{pid},{hz},{seq},{qpc},{tid},{frame},{event},{id}")
                    .and_then(|_| {
                        if event == "meter" {
                            out.flush()
                        } else {
                            Ok(())
                        }
                    });
                if let Err(e) = result {
                    tracing::warn!(error=%e,"AMD SR trace write stopped");
                    break;
                }
            }
        })?;
    Ok(Trace {
        seq: Mutex::new(0),
        tx,
    })
}
fn trace() -> Option<&'static Trace> {
    static TRACE: OnceLock<Option<Trace>> = OnceLock::new();
    TRACE
        .get_or_init(|| {
            let path = std::env::var_os("JJAM_RDNA_SR_TRACE")?;
            if !larp_shader::emit::host_is_amd() {
                return None;
            }
            start(Path::new(&path))
                .map_err(|e| {
                    tracing::warn!(error=%e,"AMD SR trace disabled");
                })
                .ok()
        })
        .as_ref()
}

#[derive(Clone, Copy)]
pub(super) struct Call(Option<(&'static Trace, u64)>);
impl Call {
    pub(super) fn begin(event: &'static str) -> Self {
        Self(trace().map(|t| (t, t.emit(event, None))))
    }
    pub(super) fn mark(self, event: &'static str) {
        if let Some((t, id)) = self.0 {
            t.emit(event, Some(id));
        }
    }
    pub(super) fn upscaled(self, planes: [f32; 2], fov: f32, inverted: bool, reset: bool) {
        if let Some((t, id)) = self.0 {
            let sample = pose::enabled().then(|| {
                pose::Sample::new(crate::dlssfg::rdna_view(planes, fov, inverted), fov, reset)
            });
            t.emit_pose("sr_ok", Some(id), sample);
        }
    }
}
pub(super) fn present<T>(run: impl FnOnce() -> T) -> T {
    let call = Call::begin("present_in");
    let value = run();
    call.mark("present_out");
    value
}
pub(super) fn meter(qpc: u64) {
    if let Some(t) = trace() {
        t.emit("meter", Some(qpc));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rdna_sr_calls_interleave_and_queue_gaps_are_visible() {
        let (tx, rx) = mpsc::sync_channel::<Row>(3);
        let t = Trace {
            seq: Mutex::new(0),
            tx,
        };
        let sr = t.emit("sr_in", None);
        let p = t.emit("present_in", None);
        t.emit("sr_ok", Some(sr));
        t.emit("meter", Some(4000));
        let rows = rx.try_iter().collect::<Vec<_>>();
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0].id, rows[2].id);
        assert_ne!(sr, p);
        assert!(rows.windows(2).all(|w| w[0].qpc <= w[1].qpc));
        t.emit("present_out", Some(p));
        let end = rx.try_recv().unwrap();
        assert_eq!(end.seq, 5);
        assert_eq!(end.id, p);
    }
    #[test]
    fn rdna_sr_requires_a_new_absolute_path() {
        assert!(create(Path::new("sr.csv")).is_err());
        let path = std::env::temp_dir().join(format!(
            "rdna-sr-test-{}-{}.csv",
            std::process::id(),
            larp_core::flight::qpc_now()
        ));
        drop(create(&path).unwrap());
        assert!(create(&path).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap().trim_end(), HEADER);
        std::fs::remove_file(path).unwrap();
    }
}
