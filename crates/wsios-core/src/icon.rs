//! Decoding app icons. Apple ships "CgBI" PNGs (raw deflate, BGRA,
//! premultiplied alpha) that ordinary decoders reject; this converts them.
//! Handles 8-bit RGBA non-interlaced images, which is what iOS icons are.

use flate2::read::{DeflateDecoder, ZlibDecoder};
use std::io::Read;

pub struct Rgba {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

fn be32(b: &[u8]) -> u32 {
    u32::from_be_bytes([b[0], b[1], b[2], b[3]])
}

fn paeth(a: i32, b: i32, c: i32) -> i32 {
    let p = a + b - c;
    let (pa, pb, pc) = ((p - a).abs(), (p - b).abs(), (p - c).abs());
    if pa <= pb && pa <= pc { a } else if pb <= pc { b } else { c }
}

/// Decode a PNG (normal or CgBI) with 8-bit RGBA / RGB pixels.
pub fn decode(png: &[u8]) -> Option<Rgba> {
    if png.get(..8)? != b"\x89PNG\r\n\x1a\n" {
        return None;
    }
    let (mut pos, mut cgbi, mut idat) = (8usize, false, Vec::new());
    let (mut w, mut h, mut depth, mut ctype, mut interlace) = (0, 0, 0u8, 0u8, 0u8);
    while pos + 8 <= png.len() {
        let len = be32(&png[pos..]) as usize;
        let kind = png.get(pos + 4..pos + 8)?;
        let data = png.get(pos + 8..pos + 8 + len)?;
        match kind {
            b"CgBI" => cgbi = true,
            b"IHDR" => {
                w = be32(data);
                h = be32(&data[4..]);
                depth = data[8];
                ctype = data[9];
                interlace = data[12];
            }
            b"IDAT" => idat.extend_from_slice(data),
            b"IEND" => break,
            _ => {}
        }
        pos += 12 + len;
    }
    let channels = match ctype {
        6 => 4usize,
        2 => 3usize,
        _ => return None,
    };
    if depth != 8 || interlace != 0 || w == 0 || h == 0 || w > 4096 || h > 4096 {
        return None;
    }
    let mut raw = Vec::new();
    if cgbi {
        DeflateDecoder::new(&idat[..]).read_to_end(&mut raw).ok()?;
    } else {
        ZlibDecoder::new(&idat[..]).read_to_end(&mut raw).ok()?;
    }
    let stride = w as usize * channels;
    if raw.len() < (stride + 1) * h as usize {
        return None;
    }
    // Unfilter in place into `img`.
    let mut img = vec![0u8; stride * h as usize];
    for y in 0..h as usize {
        let f = raw[y * (stride + 1)];
        let line = &raw[y * (stride + 1) + 1..(y + 1) * (stride + 1)];
        for x in 0..stride {
            let a = if x >= channels { img[y * stride + x - channels] as i32 } else { 0 };
            let b = if y > 0 { img[(y - 1) * stride + x] as i32 } else { 0 };
            let c = if x >= channels && y > 0 { img[(y - 1) * stride + x - channels] as i32 } else { 0 };
            let v = line[x] as i32;
            let out = match f {
                0 => v,
                1 => v + a,
                2 => v + b,
                3 => v + (a + b) / 2,
                4 => v + paeth(a, b, c),
                _ => return None,
            };
            img[y * stride + x] = out as u8;
        }
    }
    let mut pixels = Vec::with_capacity(w as usize * h as usize * 4);
    for px in img.chunks_exact(channels) {
        let (mut r, mut g, mut b, a) = (px[0], px[1], px[2], if channels == 4 { px[3] } else { 255 });
        if cgbi {
            std::mem::swap(&mut r, &mut b);
            if a != 0 && a != 255 {
                let un = |c: u8| ((c as u32 * 255 + a as u32 / 2) / a as u32).min(255) as u8;
                (r, g, b) = (un(r), un(g), un(b));
            }
        }
        pixels.extend_from_slice(&[r, g, b, a]);
    }
    Some(Rgba { width: w, height: h, pixels })
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::{write::DeflateEncoder, Compression};
    use std::io::Write;

    fn chunk(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
        let mut v = (data.len() as u32).to_be_bytes().to_vec();
        v.extend(kind);
        v.extend(data);
        v.extend([0, 0, 0, 0]); // CRC not checked
        v
    }

    #[test]
    fn decodes_cgbi_one_pixel() {
        // One BGRA premultiplied pixel: B=0, G=0, R=100 at alpha=200.
        let mut z = DeflateEncoder::new(Vec::new(), Compression::default());
        z.write_all(&[0, 0, 0, 100, 200]).unwrap();
        let idat = z.finish().unwrap();
        let mut ihdr = 1u32.to_be_bytes().to_vec();
        ihdr.extend(1u32.to_be_bytes());
        ihdr.extend([8, 6, 0, 0, 0]);
        let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
        png.extend(chunk(b"CgBI", &[0; 4]));
        png.extend(chunk(b"IHDR", &ihdr));
        png.extend(chunk(b"IDAT", &idat));
        png.extend(chunk(b"IEND", &[]));
        let i = decode(&png).unwrap();
        assert_eq!((i.width, i.height), (1, 1));
        assert_eq!(i.pixels, vec![128, 0, 0, 200]); // 100*255/200 = 127.5 → 128
    }
}
