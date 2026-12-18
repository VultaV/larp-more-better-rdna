// SPDX-License-Identifier: GPL-3.0-or-later
//! Camera samples for trajectory QA. Each sample travels in its successful
//! SR trace row. The writer never re-reads a newer camera at Present time.
use std::{
    fs::File,
    io::{self, BufWriter, Write},
    path::Path,
    sync::{
        Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering::Relaxed},
    },
    time::Instant,
};

const HEADER: &str = "schema,pid,sr_seq,qpc,call,valid,reset,x,y,z,fx,fy,fz,ux,uy,uz,fov,aspect";
static ENABLED: AtomicBool = AtomicBool::new(false);
static GUIDED: AtomicBool = AtomicBool::new(false);
static CUTS: AtomicU64 = AtomicU64::new(0);
type View = (u64, u64, Instant, [f32; 2]);
static SAMPLE: Mutex<Option<View>> = Mutex::new(None);

/// Last successful SR recording, for the isolated observation pad only.
/// A projection cut or dropped publication invalidates the current route.
/// The SR producer never waits on the input poller.
#[doc(hidden)]
pub fn rdna_qa_view() -> Option<View> {
    let v = SAMPLE.lock().ok().and_then(|v| *v)?;
    (GUIDED.load(Relaxed) && v.1 == CUTS.load(Relaxed)).then_some(v)
}

pub(super) fn enabled() -> bool {
    ENABLED.load(Relaxed)
}

fn create(path: &Path) -> io::Result<BufWriter<File>> {
    if !path.is_absolute() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let mut out = BufWriter::new(File::create_new(path.with_file_name("pose.csv"))?);
    writeln!(out, "{HEADER}")?;
    out.flush()?;
    Ok(out)
}

// Called only for a live, AMD-gated SR trace. No implicit overwrite or
// fallback location. Pose failures leave the SR ordering control alone.
pub(super) fn open(path: &Path) -> Option<BufWriter<File>> {
    if std::env::var_os("JJAM_RDNA_POSE").as_deref() != Some(std::ffi::OsStr::new("1")) {
        return None;
    }
    match create(path) {
        Ok(out) => {
            if std::env::var_os("JJAM_RDNA_GUIDE").is_some()
                && std::env::var("JJAM_RDNA_OBSERVE").as_deref() == Ok("1")
            {
                GUIDED.store(true, Relaxed);
            }
            ENABLED.store(true, Relaxed);
            tracing::info!("RDNA camera trace enabled");
            Some(out)
        }
        Err(e) => {
            tracing::warn!(error = %e, "RDNA camera trace unavailable");
            None
        }
    }
}

pub(super) struct Sample {
    values: Option<[f32; 11]>,
    reset: bool,
}

impl Sample {
    pub(super) fn new(view: Option<([[f32; 3]; 4], f32)>, fov: f32, reset: bool) -> Self {
        let values = view.and_then(|([_, up, forward, at], aspect)| {
            let [x, y, z] = at;
            let [fx, fy, fz] = forward;
            let [ux, uy, uz] = up;
            let row = [x, y, z, fx, fy, fz, ux, uy, uz, fov, aspect];
            (row.iter().all(|v| v.is_finite())
                && fov > 0.0
                && fov < std::f32::consts::PI
                && aspect > 0.0)
                .then_some(row)
        });
        Self { values, reset }
    }

    fn focus(&self) -> Option<[f32; 2]> {
        // Nominal camera arm measured during pitch-only observations.
        // This is a view proxy, never a read of vehicle state.
        let v = self.values?;
        let x = v[0] + 6.6 * v[3];
        let y = v[1] + 6.6 * v[4];
        (!self.reset && x.is_finite() && y.is_finite()).then_some([x, y])
    }

    pub(super) fn publish(&self, seq: u64) {
        if !GUIDED.load(Relaxed) {
            return;
        }
        if let Some(xy) = self.focus()
            && let Ok(mut slot) = SAMPLE.try_lock()
        {
            *slot = Some((seq, CUTS.load(Relaxed), Instant::now(), xy));
        } else {
            CUTS.fetch_add(1, Relaxed);
        }
    }

    pub(super) fn write(
        &self,
        out: &mut impl Write,
        pid: u32,
        seq: u64,
        qpc: u64,
        id: u64,
    ) -> io::Result<()> {
        let valid = u8::from(self.values.is_some());
        let reset = u8::from(self.reset);
        write!(out, "1,{pid},{seq},{qpc},{id},{valid},{reset}")?;
        for v in self.values.unwrap_or([0.0; 11]) {
            write!(out, ",{v}")?;
        }
        writeln!(out)?;
        out.flush()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASIS: [[f32; 3]; 4] = [[1., 0., 0.], [0., 0., 1.], [0., 1., 0.], [100., -10., 1.5]];

    #[test]
    fn rdna_pose_guidance_uses_the_focus_point_and_rejects_cuts() {
        let view = Some((BASIS, 1.77));
        let [x, y] = Sample::new(view, 1., false).focus().unwrap();
        assert_eq!(x, 100.);
        assert!((y + 3.4).abs() < 0.001);
        assert!(Sample::new(view, 1., true).focus().is_none());
        assert!(Sample::new(None, 1., false).focus().is_none());
    }

    #[test]
    fn rdna_pose_preserves_call_and_screen_axes() {
        let mut out = Vec::new();
        Sample::new(Some((BASIS, 1.75)), 1.0, false)
            .write(&mut out, 1, 3, 66, 2)
            .unwrap();
        assert_eq!(out, b"1,1,3,66,2,1,0,100,-10,1.5,0,1,0,0,0,1,1,1.75\n");
    }

    #[test]
    fn rdna_pose_rejects_nonfinite_or_missing_samples_without_copying_a_prior_view() {
        let mut bad = BASIS;
        bad[3][2] = f32::NAN;
        for view in [None, Some((bad, 1.0)), Some((BASIS, -1.0))] {
            let mut out = Vec::new();
            Sample::new(view, 1.0, true)
                .write(&mut out, 7, 9, 55, 4)
                .unwrap();
            assert_eq!(out, b"1,7,9,55,4,0,1,0,0,0,0,0,0,0,0,0,0,0\n");
        }
    }

    #[test]
    fn rdna_pose_requires_fresh_sibling_file() {
        assert!(create(Path::new("sr.csv")).is_err());
        let dir = std::env::temp_dir().join(format!(
            "rdna-pose-{}-{}",
            std::process::id(),
            larp_core::flight::qpc_now()
        ));
        std::fs::create_dir(&dir).unwrap();
        let path = dir.join("sr.csv");
        drop(create(&path).unwrap());
        assert!(create(&path).is_err());
        assert_eq!(
            std::fs::read_to_string(dir.join("pose.csv"))
                .unwrap()
                .trim_end(),
            HEADER
        );
        std::fs::remove_file(dir.join("pose.csv")).unwrap();
        std::fs::remove_dir(dir).unwrap();
    }
}
