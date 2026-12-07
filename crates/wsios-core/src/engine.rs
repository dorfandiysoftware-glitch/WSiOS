//! Engine component management, WSA-style: the touchHLE build is not shipped
//! with the shell; it is downloaded (and checksum-verified) on first use.

use sha2::{Digest, Sha256};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};

/// Default location of the manifest published by the WSiOS release workflow.
pub const DEFAULT_MANIFEST_URL: &str =
    "https://github.com/dorfandiysoftware-glitch/WSiOS/releases/latest/download/engine-manifest.json";

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
pub struct Manifest {
    pub version: String,
    /// zip containing the engine folder (touchHLE.exe + data files)
    pub url: String,
    pub sha256: String,
    /// relative path of the executable inside the zip
    pub exe: String,
}

#[derive(Debug, thiserror::Error)]
pub enum EngineError {
    #[error("network: {0}")]
    Net(String),
    #[error("checksum mismatch (expected {expected}, got {got}); download discarded")]
    Checksum { expected: String, got: String },
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
    #[error("zip: {0}")]
    Zip(#[from] zip::result::ZipError),
    #[error("manifest: {0}")]
    Json(#[from] serde_json::Error),
    #[error("engine is not installed")]
    NotInstalled,
    #[error("unsafe path in engine archive: {0}")]
    UnsafePath(String),
}

pub fn default_dir() -> PathBuf {
    dirs::data_local_dir().unwrap_or_else(|| PathBuf::from(".")).join("WSiOS").join("engine")
}

pub fn sha256_hex(data: &[u8]) -> String {
    Sha256::digest(data).iter().map(|b| format!("{b:02x}")).collect()
}

fn get(url: &str) -> Result<Vec<u8>, EngineError> {
    let resp = ureq::get(url).call().map_err(|e| EngineError::Net(e.to_string()))?;
    let mut v = Vec::new();
    resp.into_reader().take(1 << 30).read_to_end(&mut v)?;
    Ok(v)
}

pub fn fetch_manifest(url: &str) -> Result<Manifest, EngineError> {
    Ok(serde_json::from_slice(&get(url)?)?)
}

/// Extract a zip into `dest`, refusing entries that escape it.
pub fn extract_zip(data: &[u8], dest: &Path) -> Result<(), EngineError> {
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(data))?;
    for i in 0..z.len() {
        let mut f = z.by_index(i)?;
        let Some(rel) = f.enclosed_name() else {
            return Err(EngineError::UnsafePath(f.name().to_owned()));
        };
        let out = dest.join(rel);
        if f.is_dir() {
            std::fs::create_dir_all(&out)?;
        } else {
            if let Some(p) = out.parent() {
                std::fs::create_dir_all(p)?;
            }
            let mut o = std::fs::File::create(&out)?;
            std::io::copy(&mut f, &mut o)?;
        }
    }
    Ok(())
}

/// Download + verify + install. Installs into `<dir>/<version>/` and writes
/// `<dir>/current.json`. Nothing is installed if the checksum is wrong.
pub fn install(dir: &Path, m: &Manifest) -> Result<(), EngineError> {
    let data = get(&m.url)?;
    install_bytes(dir, m, &data)
}

pub fn install_bytes(dir: &Path, m: &Manifest, data: &[u8]) -> Result<(), EngineError> {
    let got = sha256_hex(data);
    if !got.eq_ignore_ascii_case(&m.sha256) {
        return Err(EngineError::Checksum { expected: m.sha256.clone(), got });
    }
    let target = dir.join(&m.version);
    let tmp = dir.join(format!("{}.tmp", m.version));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp)?;
    extract_zip(data, &tmp)?;
    let _ = std::fs::remove_dir_all(&target);
    std::fs::rename(&tmp, &target)?;
    std::fs::write(dir.join("current.json"), serde_json::to_vec_pretty(m)?)?;
    Ok(())
}

pub fn installed(dir: &Path) -> Option<Manifest> {
    serde_json::from_slice(&std::fs::read(dir.join("current.json")).ok()?).ok()
}

pub fn needs_update(dir: &Path, remote: &Manifest) -> bool {
    installed(dir).map_or(true, |m| m.version != remote.version)
}

/// Start the engine as a separate process for one ipa.
///
/// Output is written to `<engine dir>/../logs/last-run.log`; when the process
/// ends, its exit status is appended. Returns the log path.
pub fn launch(dir: &Path, ipa: &Path) -> Result<PathBuf, EngineError> {
    let m = installed(dir).ok_or(EngineError::NotInstalled)?;
    let root = dir.join(&m.version);
    let exe = root.join(&m.exe);
    if !exe.exists() {
        return Err(EngineError::NotInstalled);
    }
    // touchHLE looks for touchHLE_dylibs/ etc. relative to its working
    // directory, so run it from the folder that holds the executable.
    let cwd = exe.parent().unwrap_or(&root).to_path_buf();
    let logs = dir.parent().unwrap_or(dir).join("logs");
    std::fs::create_dir_all(&logs)?;
    let log_path = logs.join("last-run.log");
    let log = std::fs::File::create(&log_path)?;
    let mut child = Command::new(&exe)
        .arg(ipa)
        .current_dir(cwd)
        .stdout(log.try_clone()?)
        .stderr(log.try_clone()?)
        .spawn()?;
    std::thread::spawn(move || {
        use std::io::Write;
        let mut log = log;
        let status = child.wait();
        let _ = writeln!(log, "\n[WSiOS] engine exited: {status:?}");
    });
    Ok(log_path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Cursor, Write};

    fn zip_with(name: &str) -> Vec<u8> {
        let mut w = zip::ZipWriter::new(Cursor::new(Vec::new()));
        w.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
        w.write_all(b"x").unwrap();
        w.finish().unwrap().into_inner()
    }

    fn tmpdir(n: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("wsios-test-{n}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn installs_with_good_checksum() {
        let z = zip_with("touchHLE.exe");
        let m = Manifest { version: "1".into(), url: String::new(), sha256: sha256_hex(&z), exe: "touchHLE.exe".into() };
        let d = tmpdir("ok");
        install_bytes(&d, &m, &z).unwrap();
        assert!(d.join("1/touchHLE.exe").exists());
        assert_eq!(installed(&d), Some(m.clone()));
        assert!(!needs_update(&d, &m));
    }

    #[test]
    fn rejects_bad_checksum() {
        let z = zip_with("touchHLE.exe");
        let m = Manifest { version: "1".into(), url: String::new(), sha256: "00".into(), exe: "touchHLE.exe".into() };
        let d = tmpdir("bad");
        assert!(matches!(install_bytes(&d, &m, &z), Err(EngineError::Checksum { .. })));
        assert!(installed(&d).is_none());
    }

    #[test]
    fn rejects_zip_slip() {
        let z = zip_with("../evil.txt");
        let m = Manifest { version: "1".into(), url: String::new(), sha256: sha256_hex(&z), exe: "x".into() };
        let d = tmpdir("slip");
        assert!(matches!(install_bytes(&d, &m, &z), Err(EngineError::UnsafePath(_))));
        assert!(!d.parent().unwrap().join("evil.txt").exists());
    }
}
