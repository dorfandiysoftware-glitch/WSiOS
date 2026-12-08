//! Minimal Mach-O reader: which CPU architectures a binary has and whether
//! each slice is FairPlay-encrypted (`LC_ENCRYPTION_INFO.cryptid != 0`).
//! Only reads headers; never decrypts anything.

const FAT_MAGIC: u32 = 0xcafebabe;
const MH_MAGIC: u32 = 0xfeedface;
const MH_MAGIC_64: u32 = 0xfeedfacf;
const LC_ENCRYPTION_INFO: u32 = 0x21;
const LC_ENCRYPTION_INFO_64: u32 = 0x2c;
const CPU_ARCH_ABI64: u32 = 0x0100_0000;
const CPU_TYPE_ARM: u32 = 12;
const LC_SEGMENT: u32 = 0x1;
const S_SYMBOL_STUBS: u32 = 0x8;
// Expected first instructions of a lazy-binding stub (see touchHLE dyld.rs).
const STUB12: [u32; 2] = [0xe59fc000, 0xe59cf000];
const STUB16: [u32; 3] = [0xe59fc004, 0xe08fc00c, 0xe59cf000];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Slice {
    pub arch: String,
    pub encrypted: bool,
    /// The headers disagree with the code (e.g. the lazy-binding stubs are not
    /// where the section table says). Such files come from broken re-packers
    /// and cannot be loaded.
    pub damaged: bool,
}

fn rd32(b: &[u8], o: usize, big: bool) -> Option<u32> {
    let s = b.get(o..o + 4)?;
    let a = [s[0], s[1], s[2], s[3]];
    Some(if big { u32::from_be_bytes(a) } else { u32::from_le_bytes(a) })
}

fn arch_name(cpu: u32, sub: u32) -> String {
    if cpu == CPU_TYPE_ARM {
        return match sub & 0xff {
            6 => "armv6".into(),
            9 => "armv7".into(),
            11 => "armv7s".into(),
            n => format!("arm(sub {n})"),
        };
    }
    if cpu == CPU_TYPE_ARM | CPU_ARCH_ABI64 {
        return "arm64".into();
    }
    format!("cpu {cpu:#x}")
}

fn thin(b: &[u8]) -> Option<Slice> {
    let magic = rd32(b, 0, false)?;
    let is64 = match magic {
        MH_MAGIC => false,
        MH_MAGIC_64 => true,
        _ => return None,
    };
    let cpu = rd32(b, 4, false)?;
    let sub = rd32(b, 8, false)?;
    let ncmds = rd32(b, 16, false)?;
    let mut off = if is64 { 32 } else { 28 };
    let mut encrypted = false;
    let mut damaged = false;
    for _ in 0..ncmds.min(4096) {
        let cmd = rd32(b, off, false)?;
        let size = rd32(b, off + 4, false)? as usize;
        if size < 8 {
            break;
        }
        if cmd == LC_ENCRYPTION_INFO || cmd == LC_ENCRYPTION_INFO_64 {
            // encryption_info_command: cmd, cmdsize, cryptoff, cryptsize, cryptid
            encrypted = rd32(b, off + 16, false)? != 0;
        }
        if cmd == LC_SEGMENT && !is64 {
            // segment_command: cmd,size,segname[16],vmaddr,vmsize,fileoff,filesize,
            // maxprot,initprot,nsects,flags; then 68-byte section_32 entries.
            let nsects = rd32(b, off + 48, false)? as usize;
            for k in 0..nsects.min(64) {
                let so = off + 56 + k * 68;
                // section_32: sectname[16] segname[16] addr size offset align reloff
                // nreloc flags reserved1 reserved2
                let (Some(size), Some(foff), Some(flags), Some(stub_size)) = (
                    rd32(b, so + 36, false),
                    rd32(b, so + 40, false),
                    rd32(b, so + 56, false),
                    rd32(b, so + 64, false),
                ) else { break };
                if flags & 0xff == S_SYMBOL_STUBS && size > 0 && cpu == CPU_TYPE_ARM {
                    let want: &[u32] = match stub_size {
                        12 => &STUB12,
                        16 => &STUB16,
                        _ => continue,
                    };
                    for (j, &w) in want.iter().enumerate() {
                        if rd32(b, foff as usize + j * 4, false) != Some(w) {
                            damaged = true;
                        }
                    }
                }
            }
        }
        off += size;
    }
    Some(Slice { arch: arch_name(cpu, sub), encrypted, damaged })
}

/// Parse a (possibly fat) Mach-O file. Returns one entry per architecture.
pub fn inspect(data: &[u8]) -> Vec<Slice> {
    if rd32(data, 0, true) == Some(FAT_MAGIC) {
        let n = rd32(data, 4, true).unwrap_or(0).min(16) as usize;
        let mut out = Vec::new();
        for i in 0..n {
            let e = 8 + i * 20;
            let (Some(offset), Some(size)) = (rd32(data, e + 8, true), rd32(data, e + 12, true)) else { break };
            let (offset, size) = (offset as usize, size as usize);
            if let Some(s) = data.get(offset..offset.saturating_add(size).min(data.len())).and_then(thin) {
                out.push(s);
            }
        }
        out
    } else {
        thin(data).into_iter().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn thin_bytes(cpu: u32, sub: u32, cryptid: Option<u32>) -> Vec<u8> {
        let mut v = Vec::new();
        let ncmds = cryptid.is_some() as u32;
        for x in [MH_MAGIC, cpu, sub, 2, ncmds, if cryptid.is_some() { 20 } else { 0 }, 0] {
            v.extend(x.to_le_bytes());
        }
        if let Some(c) = cryptid {
            for x in [LC_ENCRYPTION_INFO, 20, 0x1000, 0x1000, c] {
                v.extend(x.to_le_bytes());
            }
        }
        v
    }

    #[test]
    fn thin_encrypted_armv7() {
        let s = inspect(&thin_bytes(12, 9, Some(1)));
        assert_eq!(s, vec![Slice { arch: "armv7".into(), encrypted: true, damaged: false }]);
    }

    #[test]
    fn thin_plain_armv6() {
        let s = inspect(&thin_bytes(12, 6, Some(0)));
        assert_eq!(s, vec![Slice { arch: "armv6".into(), encrypted: false, damaged: false }]);
    }

    #[test]
    fn fat_two_slices() {
        let a = thin_bytes(12, 6, Some(0));
        let b = thin_bytes(12, 9, Some(0));
        let mut v = Vec::new();
        v.extend(FAT_MAGIC.to_be_bytes());
        v.extend(2u32.to_be_bytes());
        let base = 8 + 40;
        for (i, s) in [&a, &b].iter().enumerate() {
            let off = base + if i == 0 { 0 } else { a.len() };
            for x in [12u32, 0, off as u32, s.len() as u32, 0] {
                v.extend(x.to_be_bytes());
            }
        }
        v.extend(&a);
        v.extend(&b);
        let s = inspect(&v);
        assert_eq!(s.len(), 2);
        assert_eq!(s[1].arch, "armv7");
    }

    #[test]
    fn garbage_is_empty() {
        assert!(inspect(b"not a macho").is_empty());
    }
}

#[cfg(test)]
mod damaged_tests {
    use super::*;

    /// A thin armv6 file with one __symbol_stub4 section whose first stub is
    /// either valid or text.
    fn with_stub(valid: bool) -> Vec<u8> {
        let mut v = Vec::new();
        let seg_size = 56 + 68;
        for x in [MH_MAGIC, 12, 6, 2, 1, seg_size as u32, 0] {
            v.extend(x.to_le_bytes());
        }
        v.extend(LC_SEGMENT.to_le_bytes());
        v.extend((seg_size as u32).to_le_bytes());
        v.extend([0u8; 16]); // segname
        for _ in 0..4 { v.extend(0u32.to_le_bytes()); } // vmaddr vmsize fileoff filesize
        for _ in 0..2 { v.extend(0u32.to_le_bytes()); } // maxprot initprot
        v.extend(1u32.to_le_bytes()); // nsects
        v.extend(0u32.to_le_bytes()); // flags
        let stub_off = 28 + seg_size;
        v.extend([0u8; 32]); // sectname + segname
        v.extend(0u32.to_le_bytes()); // addr
        v.extend(12u32.to_le_bytes()); // size
        v.extend((stub_off as u32).to_le_bytes()); // offset
        v.extend(0u32.to_le_bytes()); // align
        v.extend(0u32.to_le_bytes()); // reloff
        v.extend(0u32.to_le_bytes()); // nreloc
        v.extend(S_SYMBOL_STUBS.to_le_bytes()); // flags
        v.extend(0u32.to_le_bytes()); // reserved1
        v.extend(12u32.to_le_bytes()); // reserved2 = stub size
        if valid {
            for x in [0xe59fc000u32, 0xe59cf000, 0] { v.extend(x.to_le_bytes()); }
        } else {
            v.extend(b"applicationWill");
        }
        v
    }

    #[test]
    fn valid_stub_is_ok() {
        assert!(!inspect(&with_stub(true))[0].damaged);
    }

    #[test]
    fn text_in_stub_section_is_damaged() {
        assert!(inspect(&with_stub(false))[0].damaged);
    }
}
