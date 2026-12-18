// SPDX-License-Identifier: GPL-3.0-or-later
//! Local RDNA handoff. Derived from LMB launch.rs, using a fresh environment
//! and the isolated 274 layout. No launch overrides or parent LARP variables.
use crate::profile::{self, ENGINE, Mode};
use anyhow::{Context, Result, bail, ensure};
use std::{
    env,
    ffi::OsString,
    fs::File,
    io::Write,
    os::windows::process::CommandExt,
    path::Path,
    process::{Command, Stdio},
    time::{SystemTime, UNIX_EPOCH},
};
use windows::Win32::{
    Foundation::{CloseHandle, ERROR_NO_MORE_FILES, HANDLE},
    Graphics::Dxgi::{CreateDXGIFactory1, DXGI_ERROR_NOT_FOUND, IDXGIFactory1},
    System::{
        Diagnostics::ToolHelp::{
            CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
            TH32CS_SNAPPROCESS,
        },
        Threading::CREATE_NO_WINDOW,
    },
};

pub const OPTIONS: &[(&str, &str)] = &[
    ("LARP_RESOLUTION", "3840x2160"),
    ("LARP_FRAME_RATE", "60"),
    ("LARP_DISPLAY_MODE", "borderless"),
    ("LARP_UPSCALER", "fsr"),
    ("LARP_UPSCALER_SCALE", "0.6666666666666666"),
    ("LARP_SHARPENING", "0"),
    ("LARP_RT", "hardware"),
    ("LARP_FRAME_GENERATION", "off"),
    ("LARP_XESS_FG", "0"),
    ("LARP_PERF_OVERLAY", "0"),
    ("LARP_LOG", "info"),
    ("LARP_NO_MODS", "1"),
    ("LARP_TRAINER", "0"),
    ("LARP_D3D12_DRED", "1"),
    ("LARP_ONE_QUEUE", "1"),
    ("JJAM_RDNA_RT_OWNER", "1"),
    ("JJAM_RDNA_WIDE_VARYINGS", "1"),
    ("JJAM_RDNA_PRIMARY_CLOSE", "1"),
];
const HOST: &[&str] = &[
    "SYSTEMROOT",
    "WINDIR",
    "SYSTEMDRIVE",
    "COMSPEC",
    "PROGRAMFILES",
    "PROGRAMFILES(X86)",
    "PROGRAMW6432",
    "COMMONPROGRAMFILES",
    "COMMONPROGRAMFILES(X86)",
    "COMMONPROGRAMW6432",
    "PROGRAMDATA",
    "ALLUSERSPROFILE",
    "PROCESSOR_ARCHITECTURE",
    "NUMBER_OF_PROCESSORS",
    "PROCESSOR_LEVEL",
    "PROCESSOR_REVISION",
    "PROCESSOR_IDENTIFIER",
    "USERNAME",
    "USERDOMAIN",
    "COMPUTERNAME",
    "OS",
    "PUBLIC",
    "USERPROFILE",
    "HOMEDRIVE",
    "HOMEPATH",
];
fn from_wide(chars: &[u16]) -> String {
    String::from_utf16_lossy(&chars[..chars.iter().position(|&v| v == 0).unwrap_or(chars.len())])
}
pub fn adapter() -> Result<String> {
    let factory: IDXGIFactory1 = unsafe { CreateDXGIFactory1()? };
    for i in 0..64 {
        let device = match unsafe { factory.EnumAdapters1(i) } {
            Ok(v) => v,
            Err(e) if e.code() == DXGI_ERROR_NOT_FOUND => break,
            Err(e) => return Err(e.into()),
        };
        let info = unsafe { device.GetDesc1()? };
        let name = from_wide(&info.Description);
        if info.VendorId == 0x1002 && info.DeviceId == 0x7550 && name.contains("RX 9070 XT") {
            return Ok(name);
        }
    }
    bail!("The validated Radeon RX 9070 XT was not found")
}

fn is_player(name: &str) -> bool {
    matches!(
        name.to_ascii_lowercase().as_str(),
        "jjamppong.exe"
            | "larp.exe"
            | "larp-engine.exe"
            | "vodka.exe"
            | "larp-amd.exe"
            | "larp-launcher.exe"
            | "jjampponglauncher.exe"
            | "jaxe.exe"
            | "kelvaroq-engine.exe"
    )
}
struct Snapshot(HANDLE);
impl Drop for Snapshot {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}
pub fn ensure_idle() -> Result<()> {
    let snapshot = Snapshot(unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0)? });
    let mut entry = PROCESSENTRY32W {
        dwSize: size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    unsafe {
        Process32FirstW(snapshot.0, &mut entry)?;
    }
    loop {
        if entry.th32ProcessID != std::process::id() && is_player(&from_wide(&entry.szExeFile)) {
            bail!("Close the other game or launcher before pressing Play");
        }
        if let Err(e) = unsafe { Process32NextW(snapshot.0, &mut entry) } {
            if e.code() == ERROR_NO_MORE_FILES.to_hresult() {
                break;
            }
            return Err(e.into());
        }
    }
    Ok(())
}

fn command(
    root: &Path,
    title: &Path,
    mode: Mode,
    host: impl Iterator<Item = (OsString, OsString)>,
) -> Result<Command> {
    let bin = root.join("bin");
    let work = mode.data_root(root);
    let mut c = Command::new(bin.join("Jjamppong.exe"));
    c.current_dir(&bin)
        .env_clear()
        .stdin(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW.0);
    let mut windows = None;
    for (name, value) in host {
        let key = name.to_string_lossy().to_ascii_uppercase();
        if key == "SYSTEMROOT" {
            windows = Some(std::path::PathBuf::from(&value));
        }
        if HOST.contains(&key.as_str()) {
            c.env(key, value);
        }
    }
    let os = windows.context("Missing SystemRoot")?;
    c.env("PATH", env::join_paths([os.join("System32"), os])?);
    c.args(["run"])
        .arg(title)
        .args(["--execute", "--console", "series-x", "--", "-skipToIIS"]);
    for &(k, v) in OPTIONS {
        c.env(k, v);
    }
    for (k, sub) in [
        ("LOCALAPPDATA", "local"),
        ("APPDATA", "roaming"),
        ("TEMP", "temp"),
        ("TMP", "temp"),
        ("LARP_DATA_DIR", "data"),
        ("LARP_CACHE_DIR", "cache"),
        ("LARP_PIPELINE_CACHE_DIR", "cache/pipelines"),
        ("LARP_BINDINGS_INI", "bindings.ini"),
        ("LARP_SHADER_REPLACE", "empty-replacements"),
        ("LARP_SCREENSHOTS", "frames"),
    ] {
        c.env(k, work.join(sub));
    }
    c.env("LARP_FSR_PATH", bin.join("fsr"))
        .env("LARP_XESS_PATH", bin.join("OptiScaler"));
    if mode == Mode::Verify {
        for (k, sub) in [
            ("LARP_INPUT_SCRIPT", "player.txt"),
            ("LARP_PGO_STOP_FILE", "finish.request"),
            ("LARP_CAPTURE", "frames"),
            ("JJAM_RDNA_SR_TRACE", "sr.csv"),
            ("JJAM_RDNA_DISPLAY", "display.csv"),
            ("JJAM_RDNA_TRACE", "title.csv"),
        ] {
            c.env(k, work.join(sub));
        }
        c.env("LARP_INPUT_SCRIPT_ANCHOR", "rdna_player")
            .env("JJAM_RDNA_MANUAL_SHOTS", "1")
            .env("JJAM_RDNA_FULLRES", "1");
    }
    Ok(c)
}

fn record(c: &Command, root: &Path, adapter: &str) -> Result<String> {
    let mut report = format!(
        "parent\t{}\nengine\t{ENGINE}\nadapter\t{adapter}\nexe\t{}\ncwd\t{}\n",
        std::process::id(),
        c.get_program().to_string_lossy(),
        c.get_current_dir()
            .context("Missing engine root")?
            .display()
    );
    ensure!(c.get_program() == root.join("bin").join("Jjamppong.exe").as_os_str());
    for (k, v) in c.get_envs() {
        let key = k.to_string_lossy();
        if key.starts_with("LARP_")
            || key.starts_with("JJAM_")
            || matches!(&*key, "APPDATA" | "LOCALAPPDATA" | "TEMP" | "TMP")
        {
            let val = v.context("Missing private setting")?.to_string_lossy();
            ensure!(!val.contains(['\r', '\n', '\t']));
            report.push_str(&format!("{key}\t{val}\n"));
        }
    }
    Ok(report)
}

pub fn play(root: &Path, mode: Mode, renderer: &str) -> Result<()> {
    ensure_idle()?;
    let verified = profile::check(root, mode)?;
    let work = mode.data_root(root);
    let mut c = command(root, &verified.title, mode, env::vars_os())?;
    let mut info = record(&c, root, &verified.adapter)?;
    let renderer = renderer.replace(['\t', '\n', '\r'], " ");
    info.push_str(&format!("ui\t{renderer}\nmode\t{mode:?}\naction\tPlay\n"));
    let label = if mode == Mode::Verify {
        String::new()
    } else {
        format!(
            "session-{}-",
            SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs()
        )
    };
    let new = |name: &str| File::create_new(work.join(format!("{label}{name}")));
    let mut receipt = new("launcher-started.tsv")?;
    c.stdout(new("play.log")?).stderr(new("play.log.err")?);
    ensure_idle()?;
    let mut child = c
        .spawn()
        .context("Unable to start the verified RDNA engine")?;
    let timestamp = SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis();
    let written = writeln!(receipt, "{info}at\t{timestamp}\npid\t{}", child.id())
        .and_then(|_| receipt.sync_all());
    drop(receipt);
    // Never terminate or relaunch a child when receipt I/O fails.
    let result = child.wait()?;
    written?;
    ensure!(result.success(), "RDNA engine stopped with {result}");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsStr;
    fn sample(mode: Mode) -> Command {
        command(
            Path::new(r"D:\lab"),
            Path::new(r"C:\read only\input"),
            mode,
            [
                ("systemroot", r"C:\Windows"),
                ("LARP_UPSCALER", "dlss"),
                ("LaRp_Unknown", "x"),
                ("LMB_AUTO_UPDATE", "1"),
                ("LARP_FRAME_GENERATION", "on"),
                ("JJAM_RDNA_OBSERVE", "1"),
                ("AMDNR_PATH", "outside"),
                ("OPTISCALER_CONFIG", "old"),
                ("Path", "other"),
            ]
            .into_iter()
            .map(|(k, v)| (k.into(), v.into())),
        )
        .unwrap()
    }
    fn val<'a>(cmd: &'a Command, key: &str) -> Option<&'a OsStr> {
        cmd.get_envs()
            .find(|(k, _)| *k == OsStr::new(key))
            .and_then(|(_, v)| v)
    }
    #[test]
    fn no_duplicate_game() {
        assert!(is_player("Jjamppong.EXE") && is_player("LARP.exe"));
        assert!(!is_player("NotJjamppong.exe"));
    }
    #[test]
    fn title_is_one_argument_and_no_inherited_overrides() {
        let c = sample(Mode::Verify);
        assert_eq!(c.get_args().count(), 7);
        assert_eq!(c.get_args().nth(1), Some(OsStr::new(r"C:\read only\input")));
        assert_eq!(c.get_current_dir(), Some(Path::new(r"D:\lab\bin")));
        for k in [
            "LMB_AUTO_UPDATE",
            "LARP_UNKNOWN",
            "AMDNR_PATH",
            "JJAM_RDNA_OBSERVE",
            "OPTISCALER_CONFIG",
        ] {
            assert!(val(&c, k).is_none());
        }
        for (k, v) in [
            ("LARP_FRAME_GENERATION", "off"),
            ("LARP_XESS_FG", "0"),
            ("LARP_UPSCALER", "fsr"),
            ("LARP_UPSCALER_SCALE", "0.6666666666666666"),
            ("LARP_FRAME_RATE", "60"),
            ("LARP_RT", "hardware"),
        ] {
            assert_eq!(val(&c, k), Some(OsStr::new(v)));
        }
        let audit = record(&c, Path::new(r"D:\lab"), "AMD").unwrap();
        assert!(!audit.contains("read only"));
        assert!(audit.contains("LARP_FRAME_GENERATION\toff\n"));
    }
    #[test]
    fn desktop_is_private_without_qa_input_or_capture() {
        let c = sample(Mode::Desktop);
        for k in [
            "LARP_INPUT_SCRIPT",
            "LARP_INPUT_SCRIPT_ANCHOR",
            "LARP_PGO_STOP_FILE",
            "JJAM_RDNA_TRACE",
            "JJAM_RDNA_FULLRES",
            "LARP_CAPTURE",
        ] {
            assert!(val(&c, k).is_none());
        }
        for k in [
            "LARP_DATA_DIR",
            "LARP_CACHE_DIR",
            "APPDATA",
            "LOCALAPPDATA",
            "TEMP",
        ] {
            assert!(Path::new(val(&c, k).unwrap()).starts_with(r"D:\lab\desktop"));
        }
    }
}
