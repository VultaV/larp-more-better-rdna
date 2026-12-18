// SPDX-License-Identifier: GPL-3.0-or-later
// Windows desktop fork of LMB v0.7.0-experimental (862f596).
#![windows_subsystem = "windows"]
use anyhow::{Context, Result, bail, ensure};
use std::{env, fs::File, io::Write, path::Path};
use windows::{
    Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW},
    core::{HSTRING, w},
};
mod gui;
mod launch;
mod preset;
mod profile;
#[path = "../../apps/larp-launcher/src/window.rs"]
mod window;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Entry {
    Desktop,
    Check,
    Smoke,
    Verify,
    VerifyFsr,
}
fn entry(args: &[String]) -> Result<Entry> {
    Ok(match args {
        [] => Entry::Desktop,
        [arg] if arg == "--check" => Entry::Check,
        [arg] if arg == "--ui-smoke" => Entry::Smoke,
        [arg] if arg == "--qa-play" => Entry::Verify,
        [arg] if arg == "--qa-fsr" => Entry::VerifyFsr,
        _ => bail!("Use the local desktop or a single supported QA switch"),
    })
}
fn execute(root: &Path, task: Entry) -> Result<()> {
    match task {
        Entry::Desktop | Entry::Verify | Entry::VerifyFsr => window::run(root),
        Entry::Smoke => gui::smoke(root),
        Entry::Check => {
            launch::ensure_idle()?;
            for mode in [
                profile::Mode::Verify,
                profile::Mode::VerifyFsr,
                profile::Mode::Desktop,
            ] {
                let ready = profile::check(root, mode)?;
                ensure!(ready.adapter.contains("RX 9070 XT"));
            }
            Ok(())
        }
    }
}
fn main() {
    let args: Vec<_> = env::args().skip(1).collect();
    let result = (|| -> Result<()> {
        let exe = env::current_exe()?;
        let root = exe.parent().context("Missing launcher root")?;
        let task = entry(&args)?;
        let result = execute(root, task);
        if task == Entry::Desktop {
            if let Err(ref err) = result {
                unsafe {
                    let _ = MessageBoxW(
                        None,
                        &HSTRING::from(format!("{err:#}")),
                        w!("Jjamppong RDNA"),
                        MB_OK | MB_ICONERROR,
                    );
                }
            }
        } else if let Err(ref err) = result
            && let Ok(mut f) =
                File::create_new(root.join(format!("launcher-error-{}.txt", std::process::id())))
        {
            let _ = writeln!(f, "{err:#}");
        }
        result
    })();
    if result.is_err() {
        std::process::exit(1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn no_update_report_or_launch_override() {
        assert_eq!(entry(&[]).unwrap(), Entry::Desktop);
        for k in [
            "--update",
            "--download",
            "--play",
            "--hardware",
            "--report",
            "--finish-update",
            "--repair",
            "--qa",
        ] {
            assert!(entry(&[k.to_owned()]).is_err());
        }
        assert!(entry(&["--qa-play".into(), "--check".into()]).is_err());
    }
}
