//! Width and height of a picture from the start of its file, without decoding it: PNG, GIF, JPEG,
//! WebP, AVIF and SVG (its `width`/`height`, else its `viewBox`). Article images get them as
//! `width`/`height`, so the page doesn't jump while they load.

use std::io::Read;
use std::path::{Component, Path, PathBuf};

/// The file an image address of the site points to: `/a/b.webp` or the site's own absolute
/// address, inside `dir`, without `..`.
pub fn local_file(dir: &Path, origin: &str, src: &str) -> Option<PathBuf> {
    let origin = origin.trim_end_matches('/');
    let path = match src.strip_prefix(origin) {
        Some(rest) if !origin.is_empty() && rest.starts_with('/') => rest,
        _ => src,
    };
    if !path.starts_with('/') || path.starts_with("//") {
        return None;
    }
    let path = path.split(['?', '#']).next()?;
    let decoded = percent_encoding::percent_decode_str(path).decode_utf8().ok()?;
    let rel = Path::new(decoded.trim_start_matches('/'));
    if !rel.components().all(|c| matches!(c, Component::Normal(_))) {
        return None;
    }
    Some(dir.join(rel))
}

pub fn of_file(path: &Path) -> Option<(u32, u32)> {
    let mut buf = Vec::new();
    std::fs::File::open(path).ok()?.take(256 * 1024).read_to_end(&mut buf).ok()?;
    of_bytes(&buf)
}

pub fn of_bytes(b: &[u8]) -> Option<(u32, u32)> {
    let size = if b.starts_with(b"\x89PNG\r\n\x1a\n") && b.len() >= 24 {
        Some((be32(b, 16)?, be32(b, 20)?))
    } else if b.starts_with(b"GIF8") && b.len() >= 10 {
        Some((u32::from(le16(b, 6)?), u32::from(le16(b, 8)?)))
    } else if b.starts_with(&[0xFF, 0xD8]) {
        jpeg(b)
    } else if b.len() >= 30 && &b[0..4] == b"RIFF" && &b[8..12] == b"WEBP" {
        webp(b)
    } else if b.len() >= 12 && &b[4..8] == b"ftyp" {
        avif(b)
    } else {
        svg(b)
    };
    size.filter(|&(w, h)| w > 0 && h > 0)
}

fn be16(b: &[u8], i: usize) -> Option<u16> {
    Some(u16::from_be_bytes([*b.get(i)?, *b.get(i + 1)?]))
}
fn le16(b: &[u8], i: usize) -> Option<u16> {
    Some(u16::from_le_bytes([*b.get(i)?, *b.get(i + 1)?]))
}
fn be32(b: &[u8], i: usize) -> Option<u32> {
    Some(u32::from_be_bytes(b.get(i..i + 4)?.try_into().ok()?))
}
fn le24(b: &[u8], i: usize) -> Option<u32> {
    Some(u32::from(*b.get(i)?) | u32::from(*b.get(i + 1)?) << 8 | u32::from(*b.get(i + 2)?) << 16)
}

/// The frame header (SOFn) after the markers before it.
fn jpeg(b: &[u8]) -> Option<(u32, u32)> {
    let mut i = 2;
    while i + 9 < b.len() {
        if b[i] != 0xFF {
            i += 1;
            continue;
        }
        let marker = b[i + 1];
        if marker == 0xFF || marker == 0x01 || (0xD0..=0xD8).contains(&marker) {
            i += if marker == 0xFF { 1 } else { 2 };
            continue;
        }
        if (0xC0..=0xCF).contains(&marker) && !matches!(marker, 0xC4 | 0xC8 | 0xCC) {
            return Some((u32::from(be16(b, i + 7)?), u32::from(be16(b, i + 5)?)));
        }
        i += 2 + usize::from(be16(b, i + 2)?);
    }
    None
}

fn webp(b: &[u8]) -> Option<(u32, u32)> {
    match &b[12..16] {
        b"VP8 " => Some((u32::from(le16(b, 26)? & 0x3FFF), u32::from(le16(b, 28)? & 0x3FFF))),
        b"VP8L" => {
            let (b1, b2, b3, b4) = (u32::from(b[21]), u32::from(b[22]), u32::from(b[23]), u32::from(b[24]));
            Some((1 + (b1 | (b2 & 0x3F) << 8), 1 + (b2 >> 6 | b3 << 2 | (b4 & 0x0F) << 10)))
        }
        b"VP8X" => Some((1 + le24(b, 24)?, 1 + le24(b, 27)?)),
        _ => None,
    }
}

/// The image's `ispe` (spatial extents) property: version and flags, then width and height.
fn avif(b: &[u8]) -> Option<(u32, u32)> {
    let at = b.windows(4).position(|w| w == b"ispe")?;
    Some((be32(b, at + 8)?, be32(b, at + 12)?))
}

fn svg(b: &[u8]) -> Option<(u32, u32)> {
    let text = std::str::from_utf8(&b[..b.len().min(8192)]).ok()?;
    let start = text.find("<svg")?;
    let tag = &text[start..start + text[start..].find('>')?];
    let attr = |name: &str| -> Option<&str> {
        let mut rest = tag;
        loop {
            let at = rest.find(name)?;
            let before = rest[..at].chars().last();
            rest = &rest[at + name.len()..];
            if before.is_some_and(char::is_whitespace) && rest.trim_start().starts_with('=') {
                let v = rest.trim_start()[1..].trim_start();
                let q = v.chars().next()?;
                let v = &v[1..];
                return Some(&v[..v.find(q)?]);
            }
        }
    };
    let number = |s: &str| -> Option<f64> {
        let s = s.trim().trim_end_matches("px");
        s.parse::<f64>().ok().filter(|v| *v > 0.0)
    };
    if let (Some(w), Some(h)) = (attr("width").and_then(number), attr("height").and_then(number)) {
        return Some((w.round() as u32, h.round() as u32));
    }
    let vb: Vec<f64> = attr("viewBox")?.split([' ', ',']).filter(|s| !s.is_empty()).filter_map(|s| s.parse().ok()).collect();
    (vb.len() == 4 && vb[2] > 0.0 && vb[3] > 0.0).then(|| (vb[2].round() as u32, vb[3].round() as u32))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn headers() {
        let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
        png.extend(1200u32.to_be_bytes());
        png.extend(630u32.to_be_bytes());
        assert_eq!(of_bytes(&png), Some((1200, 630)));
        let gif = [b'G', b'I', b'F', b'8', b'9', b'a', 0x40, 0x01, 0xF0, 0x00];
        assert_eq!(of_bytes(&gif), Some((320, 240)));
        // SOI, an APP0 of 4 bytes, SOF0 with height 480 and width 640
        let jpg = [0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x04, 0x00, 0x00, 0xFF, 0xC0, 0x00, 0x11, 0x08, 0x01, 0xE0, 0x02, 0x80, 0x03, 0, 0, 0];
        assert_eq!(of_bytes(&jpg), Some((640, 480)));
        let mut vp8x = b"RIFF\0\0\0\0WEBPVP8X\x0a\0\0\0\0\0\0\0".to_vec();
        vp8x.extend([0xAF, 0x04, 0x00, 0x75, 0x02, 0x00]); // 1199 + 1, 629 + 1
        assert_eq!(of_bytes(&vp8x), Some((1200, 630)));
        let mut avif = b"\0\0\0\x1cftypavif".to_vec();
        avif.extend(b"....ispe\0\0\0\0");
        avif.extend(800u32.to_be_bytes());
        avif.extend(450u32.to_be_bytes());
        assert_eq!(of_bytes(&avif), Some((800, 450)));
        assert_eq!(of_bytes(br#"<svg xmlns="http://www.w3.org/2000/svg" width="64px" height="32">"#), Some((64, 32)));
        assert_eq!(of_bytes(br#"<?xml?><svg stroke-width="2" viewBox="0 0 24 12">"#), Some((24, 12)));
        assert_eq!(of_bytes(b"not an image"), None);
    }

    #[test]
    fn paths_stay_inside() {
        let dir = Path::new("/srv/site");
        assert_eq!(local_file(dir, "https://tools.example.com", "/img/a%20b.webp?v=2"), Some(PathBuf::from("/srv/site/img/a b.webp")));
        assert_eq!(local_file(dir, "https://tools.example.com", "https://tools.example.com/og.jpg"), Some(PathBuf::from("/srv/site/og.jpg")));
        assert_eq!(local_file(dir, "https://tools.example.com", "/../etc/passwd"), None);
        assert_eq!(local_file(dir, "https://tools.example.com", "//cdn.example.com/a.png"), None);
        assert_eq!(local_file(dir, "https://tools.example.com", "https://example.com/a.png"), None);
        assert_eq!(local_file(dir, "https://tools.example.com", "img/a.png"), None);
    }
}
