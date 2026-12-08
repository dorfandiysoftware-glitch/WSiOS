//! Reading metadata out of an `.ipa` (a zip with `Payload/<Name>.app/`).

use crate::macho::{self, Slice};
use std::io::{Read, Seek};

#[derive(Debug, thiserror::Error)]
pub enum IpaError {
    #[error("not a valid zip/ipa: {0}")]
    Zip(#[from] zip::result::ZipError),
    #[error("no Payload/*.app/Info.plist found")]
    NoInfoPlist,
    #[error("Info.plist is unreadable: {0}")]
    Plist(#[from] plist::Error),
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Compat {
    /// Should be loadable by the engine (still no guarantee it runs).
    Possible,
    /// FairPlay-encrypted; the engine refuses these by design.
    Encrypted,
    /// Only 64-bit slices; the engine supports 32-bit apps only.
    SixtyFourBitOnly,
    /// Headers and code disagree (broken re-pack); the engine cannot load it.
    Damaged,
    /// Couldn't read the executable.
    Unknown,
}

#[derive(Debug, Clone)]
pub struct IpaInfo {
    pub name: String,
    pub bundle_id: String,
    pub version: String,
    pub executable: String,
    pub slices: Vec<Slice>,
    pub compat: Compat,
    /// Raw bytes of the best-guess icon (PNG, possibly Apple-"crushed").
    pub icon: Option<Vec<u8>>,
}

fn s(d: &plist::Dictionary, k: &str) -> Option<String> {
    d.get(k)?.as_string().map(str::to_owned)
}

fn icon_candidates(d: &plist::Dictionary) -> Vec<String> {
    let mut v = Vec::new();
    if let Some(files) = d.get("CFBundleIconFiles").and_then(|x| x.as_array()) {
        v.extend(files.iter().filter_map(|x| x.as_string().map(str::to_owned)));
    }
    if let Some(f) = s(d, "CFBundleIconFile") {
        v.push(f);
    }
    if let Some(files) = d
        .get("CFBundleIcons")
        .and_then(|x| x.as_dictionary())
        .and_then(|x| x.get("CFBundlePrimaryIcon"))
        .and_then(|x| x.as_dictionary())
        .and_then(|x| x.get("CFBundleIconFiles"))
        .and_then(|x| x.as_array())
    {
        v.extend(files.iter().filter_map(|x| x.as_string().map(str::to_owned)));
    }
    v.extend(["Icon.png".into(), "Icon@2x.png".into()]);
    v
}

pub fn read<R: Read + Seek>(reader: R) -> Result<IpaInfo, IpaError> {
    let mut zip = zip::ZipArchive::new(reader)?;
    let names: Vec<String> = zip.file_names().map(str::to_owned).collect();

    let plist_path = names
        .iter()
        .find(|n| {
            let p: Vec<&str> = n.split('/').collect();
            p.len() == 3 && p[0] == "Payload" && p[1].ends_with(".app") && p[2] == "Info.plist"
        })
        .cloned()
        .ok_or(IpaError::NoInfoPlist)?;
    let app_dir = plist_path.trim_end_matches("Info.plist").to_owned();

    let mut buf = Vec::new();
    zip.by_name(&plist_path)?.read_to_end(&mut buf)?;
    let info = plist::Value::from_reader(std::io::Cursor::new(buf))?;
    let d = info.as_dictionary().ok_or(IpaError::NoInfoPlist)?;

    let executable = s(d, "CFBundleExecutable").unwrap_or_default();
    let name = s(d, "CFBundleDisplayName")
        .or_else(|| s(d, "CFBundleName"))
        .unwrap_or_else(|| executable.clone());

    let mut slices = Vec::new();
    if !executable.is_empty() {
        let mut exe = Vec::new();
        if let Ok(mut f) = zip.by_name(&format!("{app_dir}{executable}")) {
            f.read_to_end(&mut exe)?;
            slices = macho::inspect(&exe);
        }
    }
    let compat = if slices.is_empty() {
        Compat::Unknown
    } else if slices.iter().filter(|x| x.arch != "arm64").all(|x| x.damaged) {
        Compat::Damaged
    } else if slices.iter().all(|x| x.arch == "arm64") {
        Compat::SixtyFourBitOnly
    } else if slices.iter().filter(|x| x.arch != "arm64").all(|x| x.encrypted) {
        Compat::Encrypted
    } else {
        Compat::Possible
    };

    let mut icon = None;
    for c in icon_candidates(d) {
        let candidates = [format!("{app_dir}{c}"), format!("{app_dir}{c}.png")];
        for p in candidates {
            if let Ok(mut f) = zip.by_name(&p) {
                let mut b = Vec::new();
                f.read_to_end(&mut b)?;
                icon = Some(b);
                break;
            }
        }
        if icon.is_some() {
            break;
        }
    }

    Ok(IpaInfo {
        name,
        bundle_id: s(d, "CFBundleIdentifier").unwrap_or_default(),
        version: s(d, "CFBundleShortVersionString").or_else(|| s(d, "CFBundleVersion")).unwrap_or_default(),
        executable,
        slices,
        compat,
        icon,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Cursor, Write};

    fn fake_ipa(cryptid: u32) -> Vec<u8> {
        let mut dict = plist::Dictionary::new();
        dict.insert("CFBundleExecutable".into(), "Game".into());
        dict.insert("CFBundleDisplayName".into(), "Test Game".into());
        dict.insert("CFBundleIdentifier".into(), "com.example.game".into());
        let mut pl = Vec::new();
        plist::to_writer_xml(&mut pl, &plist::Value::Dictionary(dict)).unwrap();

        let mut exe = Vec::new();
        for x in [0xfeedfaceu32, 12, 9, 2, 1, 20, 0, 0x21, 20, 0, 0, cryptid] {
            exe.extend(x.to_le_bytes());
        }

        let mut w = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let o = zip::write::SimpleFileOptions::default();
        w.start_file("Payload/Game.app/Info.plist", o).unwrap();
        w.write_all(&pl).unwrap();
        w.start_file("Payload/Game.app/Game", o).unwrap();
        w.write_all(&exe).unwrap();
        w.start_file("Payload/Game.app/Icon.png", o).unwrap();
        w.write_all(b"PNG").unwrap();
        w.finish().unwrap().into_inner()
    }

    #[test]
    fn reads_plain_ipa() {
        let i = read(Cursor::new(fake_ipa(0))).unwrap();
        assert_eq!(i.name, "Test Game");
        assert_eq!(i.bundle_id, "com.example.game");
        assert_eq!(i.compat, Compat::Possible);
        assert_eq!(i.icon.as_deref(), Some(&b"PNG"[..]));
    }

    #[test]
    fn flags_encrypted() {
        let i = read(Cursor::new(fake_ipa(1))).unwrap();
        assert_eq!(i.compat, Compat::Encrypted);
    }

    #[test]
    fn rejects_non_ipa() {
        assert!(read(Cursor::new(b"hello".to_vec())).is_err());
    }
}
