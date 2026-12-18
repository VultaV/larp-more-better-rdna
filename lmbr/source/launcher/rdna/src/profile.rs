// SPDX-License-Identifier: GPL-3.0-or-later
//! Offline identity and directory checks for one locally prepared RDNA profile.
//! No release inventory, account, network or repair path is used by this app.
use anyhow::{Context, Result, bail, ensure};
use sha2::{Digest, Sha256};
use std::{
    collections::HashSet,
    fs::{self, File},
    io::{self, Read},
    os::windows::{fs::MetadataExt, io::AsRawHandle},
    path::{Path, PathBuf},
};
use windows::Win32::{
    Foundation::HANDLE,
    Storage::FileSystem::{BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle},
};

pub const ENGINE: &str = "84dcaafe974e34bc8ff7f03d128dfe7b5232e3af7096e9e44f51070318c6a23a";
const INI: &str = "2fb78483e35d2dc0b91df89cb49c48fdc2153be0a333220aeaee8d4e10b6cf43";
// Three motion/depth flags normalized by the installed provider after trial 274.
const NORMALIZED_INI: &str = "7d37a9eac3869d5aa00e059c51074b090af2dd1a8739377135210e9597a7c07e";
const FSR_INI: &str = "281efabd167f70b9d1bbe7873ecc3455498b54ddb6f2ccc0ef0c1a749275efaf";
const SETTINGS: &str = "323872c0d18e02dc53d53405654b9f1483a50716232f1175192c999c5695bc24";
const INVENTORY: &str = "5150019b33ba48cf06930aa1a1bc2293185739396186c7bd505ff13b2a527ba0";
pub const COUNT: usize = 791;
const OUTPUTS: &[&str] = &[
    "amd_bridge.log",
    "amdnr_crash.log",
    "dlssnr_mochi010.log",
    "lmxxf_backend.log",
    "OptiScaler.log",
    "optiscaler_running_Jjamppong.exe.marker",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Verify,
    VerifyFsr,
    Desktop,
}
impl Mode {
    pub fn is_qa(self) -> bool {
        self != Self::Desktop
    }
    pub fn bin(self, root: &Path) -> PathBuf {
        root.join(if self == Self::VerifyFsr {
            "bin-fsr"
        } else {
            "bin"
        })
    }
    pub fn provider(self) -> &'static str {
        if self == Self::VerifyFsr {
            "FSR FG 2×"
        } else {
            "XeFG 2×"
        }
    }
    fn valid_ini(self, hash: &str) -> bool {
        match self {
            Self::VerifyFsr => hash == FSR_INI,
            Self::Verify => hash == INI,
            Self::Desktop => hash == INI || hash == NORMALIZED_INI,
        }
    }
    pub fn data_root(self, root: &Path) -> PathBuf {
        match self {
            Self::Verify => root.join("qa-xe"),
            Self::VerifyFsr => root.join("qa-fsr"),
            Self::Desktop => root.join("desktop"),
        }
    }
}

pub struct Validated {
    pub title: PathBuf,
    pub adapter: String,
}

pub fn digest(input: &[u8]) -> String {
    format!("{:x}", Sha256::digest(input))
}
pub fn sha256(path: &Path) -> Result<String> {
    let mut file = File::open(path)?;
    let mut sha = Sha256::new();
    let mut buf = [0u8; 65536];
    loop {
        let used = file.read(&mut buf)?;
        if used == 0 {
            break;
        }
        sha.update(&buf[..used]);
    }
    Ok(format!("{:x}", sha.finalize()))
}
fn node(path: &Path, dir: bool) -> Result<()> {
    let m = path.symlink_metadata()?;
    ensure!(
        m.file_attributes() & 0x400 == 0,
        "Profile contains a reparse point"
    );
    if dir {
        ensure!(m.is_dir(), "Expected a private folder");
    } else {
        ensure!(m.is_file(), "Expected a private file");
        let file = File::open(path)?;
        let mut info = BY_HANDLE_FILE_INFORMATION::default();
        unsafe {
            GetFileInformationByHandle(HANDLE(file.as_raw_handle()), &mut info)?;
        }
        ensure!(info.nNumberOfLinks == 1, "Shared profile file");
    }
    Ok(())
}
fn components(path: &Path) -> Result<()> {
    ensure!(path.is_absolute(), "Use an absolute path");
    for p in path
        .ancestors()
        .filter(|v| v.has_root() && v.parent().is_some())
    {
        node(p, true)?;
    }
    Ok(())
}
fn file_tree(path: &Path, files: &mut HashSet<PathBuf>) -> Result<()> {
    node(path, true)?;
    for entry in fs::read_dir(path)? {
        let item = entry?;
        let path = item.path();
        if item.file_type()?.is_dir() {
            file_tree(&path, files)?;
        } else {
            node(&path, false)?;
            ensure!(files.insert(path));
        }
    }
    Ok(())
}
pub fn check_absent(path: &Path) -> Result<()> {
    match path.symlink_metadata() {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e.into()),
        Ok(_) => bail!("A previous session or pending command is present"),
    }
}
fn inventory_line(line: &str) -> Result<(&str, &str)> {
    let (sum, rel) = line.split_once("  ").context("Invalid runtime inventory")?;
    ensure!(sum.len() == 64 && sum.bytes().all(|b| b.is_ascii_hexdigit()));
    ensure!(
        !rel.contains([':', '\\', '\0', '\n', '\r'])
            && rel
                .split('/')
                .all(|s| !s.is_empty() && !s.ends_with([' ', '.']) && !matches!(s, "." | ".."))
    );
    Ok((sum, rel))
}
fn verify_modules(bin: &Path, list: &str, mode: Mode) -> Result<()> {
    ensure!(
        digest(list.as_bytes()) == INVENTORY && list.lines().count() == COUNT,
        "Runtime inventory mismatch"
    );
    let mut files = HashSet::new();
    file_tree(bin, &mut files)?;
    let exe = bin.join("Jjamppong.exe");
    ensure!(
        files.remove(&exe) && sha256(&exe)? == ENGINE,
        "Incorrect RDNA engine"
    );
    let ini = bin.join("OptiScaler.ini");
    ensure!(files.remove(&ini), "Provider settings missing");
    let hash = sha256(&ini)?;
    ensure!(mode.valid_ini(&hash), "Provider settings changed");
    for line in list.lines() {
        let (sum, rel) = inventory_line(line)?;
        let p = bin.join(rel);
        ensure!(
            files.remove(&p) && sha256(&p)? == sum,
            "Runtime file changed: {rel}"
        );
    }
    if mode == Mode::Desktop {
        for name in OUTPUTS {
            files.remove(&bin.join(name));
        }
    }
    ensure!(files.is_empty(), "Unexpected file in the runtime folder");
    Ok(())
}

pub fn check(root: &Path, mode: Mode) -> Result<Validated> {
    components(root)?;
    let manifest = root.join("rdna-local.manifest");
    node(&manifest, false).context("Open the launcher in the prepared RDNA profile")?;
    let content = fs::read_to_string(manifest)?;
    let expected = option_env!("JJAM_PROFILE_SHA256").context("This build has no local profile")?;
    ensure!(
        expected.len() == 64 && digest(content.as_bytes()) == expected,
        "Profile digest mismatch"
    );
    let mut lines = content.splitn(7, '\n');
    ensure!(lines.next() == Some("Jjamppong RDNA v1"));
    ensure!(
        lines.next() == root.to_str(),
        "This build belongs to another profile"
    );
    let title = PathBuf::from(lines.next().context("Missing local title")?);
    let title_hash = lines.next().context("Missing local fingerprint")?;
    ensure!(lines.next() == Some(ENGINE) && lines.next() == Some(INI));
    let list = lines.next().context("Missing runtime inventory")?;
    ensure!(title.is_absolute() && !title.starts_with(root) && title.is_file());
    // Only a read-only handle is used to verify the original.
    ensure!(
        sha256(&title)? == title_hash,
        "Read-only title fingerprint changed"
    );
    let work = mode.data_root(root);
    components(&work)?;
    for dir in [
        "cache",
        "cache/pipelines",
        "cache/shaders",
        "frames",
        "local",
        "roaming",
        "empty-replacements",
        "data",
        "temp",
    ] {
        node(&work.join(dir), true).with_context(|| format!("Missing private directory: {dir}"))?;
    }
    ensure!(
        fs::read_dir(work.join("empty-replacements"))?
            .next()
            .is_none(),
        "Replacements must stay empty"
    );
    let mut private_files = HashSet::new();
    for dir in ["data", "cache", "frames", "local", "roaming", "temp"] {
        file_tree(&work.join(dir), &mut private_files)?;
    }
    let ini = work.join("data/7952987A/settings.ini");
    ensure!(
        private_files.contains(&ini) && sha256(&ini)? == SETTINGS,
        "Graphics profile changed"
    );
    let bindings = work.join("bindings.ini");
    if bindings.try_exists()? {
        node(&bindings, false)?;
    } else {
        check_absent(&bindings)?;
    }
    if mode.is_qa() {
        for name in [
            "started.json",
            "exit.json",
            "finish.request",
            "player.ready",
            "player.pending",
            "play.log",
            "play.log.err",
            "launcher-started.tsv",
            "sr.csv",
            "display.csv",
            "title.csv",
        ] {
            check_absent(&work.join(name))?;
        }
        let script = work.join("player.txt");
        node(&script, false)?;
        ensure!(
            fs::read(&script)? == b"0s press A 550\n",
            "Unexpected QA script"
        );
    }
    verify_modules(&mode.bin(root), list, mode)?;
    let adapter = crate::launch::adapter()?;
    Ok(Validated { title, adapter })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn inventory_is_relative_and_fixed() {
        let good = format!("{}  fsr/renderer.dll", "a".repeat(64));
        assert_eq!(inventory_line(&good).unwrap().1, "fsr/renderer.dll");
        for bad in [
            "../x",
            "dir//x",
            "d:/x",
            "x:ads",
            "dir\\x",
            "/absolute",
            "a/./b",
            "d/ ..",
            "",
        ] {
            assert!(
                inventory_line(&format!("{ENGINE}  {bad}")).is_err(),
                "{bad}"
            );
        }
        assert!(inventory_line("abc  dir/x").is_err());
    }
    #[test]
    fn separated_directories() {
        let root = Path::new(r"D:\isolated");
        assert_eq!(Mode::Verify.data_root(root), root.join("qa-xe"));
        assert_eq!(Mode::VerifyFsr.data_root(root), root.join("qa-fsr"));
        assert_ne!(Mode::Verify.bin(root), Mode::VerifyFsr.bin(root));
        assert!(Mode::VerifyFsr.valid_ini(FSR_INI));
        assert!(!Mode::VerifyFsr.valid_ini(INI));
        assert!(!Mode::Verify.valid_ini(FSR_INI));
        assert!(!Mode::Desktop.valid_ini(FSR_INI));
        assert_eq!(Mode::Desktop.data_root(root), root.join("desktop"));
    }
    #[test]
    fn manifest_and_inventory_digests_bind_bytes() {
        assert_eq!(
            digest(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_ne!(digest(b"abc\n"), digest(b"abc\r\n"));
    }
}
