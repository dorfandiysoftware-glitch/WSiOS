//! The app library: a JSON index plus a copy of each imported ipa.

use crate::ipa::{self, Compat, IpaInfo};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    pub bundle_id: String,
    pub version: String,
    pub ipa_file: String, // file name inside the library dir
    pub icon_file: Option<String>,
    pub encrypted: bool,
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Library {
    pub entries: Vec<Entry>,
}

#[derive(Debug, thiserror::Error)]
pub enum LibraryError {
    #[error(transparent)]
    Ipa(#[from] ipa::IpaError),
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
    #[error("index: {0}")]
    Json(#[from] serde_json::Error),
    #[error("this app is encrypted (FairPlay). WSiOS cannot run encrypted apps; use a decrypted ipa from your own purchase")]
    Encrypted,
    #[error("this ipa looks damaged: its headers do not match its code (typically a broken re-pack, e.g. a mislabelled armv6/armv7 binary). Find another dump of the app")]
    Damaged,
    #[error("this app has no 32-bit code; WSiOS runs 32-bit apps only")]
    SixtyFourBitOnly,
}

pub fn default_dir() -> PathBuf {
    dirs::data_local_dir().unwrap_or_else(|| PathBuf::from(".")).join("WSiOS").join("library")
}

impl Library {
    fn index_path(dir: &Path) -> PathBuf {
        dir.join("library.json")
    }

    pub fn load(dir: &Path) -> Result<Self, LibraryError> {
        match std::fs::read(Self::index_path(dir)) {
            Ok(b) => Ok(serde_json::from_slice(&b)?),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e.into()),
        }
    }

    pub fn save(&self, dir: &Path) -> Result<(), LibraryError> {
        std::fs::create_dir_all(dir)?;
        std::fs::write(Self::index_path(dir), serde_json::to_vec_pretty(self)?)?;
        Ok(())
    }

    /// Import an ipa: validate, copy into the library, store the icon.
    /// Re-importing the same bundle id replaces the old entry.
    pub fn import(&mut self, dir: &Path, src: &Path) -> Result<Entry, LibraryError> {
        let info: IpaInfo = ipa::read(std::fs::File::open(src)?)?;
        match info.compat {
            Compat::Encrypted => return Err(LibraryError::Encrypted),
            Compat::SixtyFourBitOnly => return Err(LibraryError::SixtyFourBitOnly),
            Compat::Damaged => return Err(LibraryError::Damaged),
            _ => {}
        }
        std::fs::create_dir_all(dir)?;
        let stem: String = info
            .bundle_id
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() || c == '.' || c == '-' { c } else { '_' })
            .collect();
        let stem = if stem.is_empty() { "app".to_owned() } else { stem };
        let ipa_file = format!("{stem}.ipa");
        std::fs::copy(src, dir.join(&ipa_file))?;
        let icon_file = match &info.icon {
            Some(b) => {
                let f = format!("{stem}.png");
                std::fs::write(dir.join(&f), b)?;
                Some(f)
            }
            None => None,
        };
        let entry = Entry {
            name: info.name,
            bundle_id: info.bundle_id.clone(),
            version: info.version,
            ipa_file,
            icon_file,
            encrypted: false,
        };
        self.entries.retain(|e| e.bundle_id != info.bundle_id);
        self.entries.push(entry.clone());
        self.entries.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
        self.save(dir)?;
        Ok(entry)
    }

    pub fn remove(&mut self, dir: &Path, bundle_id: &str) -> Result<(), LibraryError> {
        if let Some(e) = self.entries.iter().find(|e| e.bundle_id == bundle_id) {
            let _ = std::fs::remove_file(dir.join(&e.ipa_file));
            if let Some(i) = &e.icon_file {
                let _ = std::fs::remove_file(dir.join(i));
            }
        }
        self.entries.retain(|e| e.bundle_id != bundle_id);
        self.save(dir)
    }
}
