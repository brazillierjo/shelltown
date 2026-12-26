//! The demo's media: images drawn by code on a small palette canvas and written as uncompressed PNG (no dependency), and one
//! text file. Stable ids, content drawn or written by the code, never read from a disk.
use super::Rng;
use shelltown_core::protocol::{MediaRef, MediaRefOrigin};

struct Canvas {
    w: usize,
    h: usize,
    px: Vec<u8>,
}

impl Canvas {
    fn new(w: usize, h: usize, fill: u8) -> Canvas {
        Canvas {
            w,
            h,
            px: vec![fill; w * h],
        }
    }
    fn set(&mut self, x: i64, y: i64, c: u8) {
        if x >= 0 && y >= 0 && (x as usize) < self.w && (y as usize) < self.h {
            self.px[y as usize * self.w + x as usize] = c;
        }
    }
    fn rect(&mut self, x0: i64, y0: i64, x1: i64, y1: i64, c: u8) {
        for y in y0..y1 {
            for x in x0..x1 {
                self.set(x, y, c);
            }
        }
    }
    fn line(&mut self, x0: i64, y0: i64, x1: i64, y1: i64, c: u8) {
        let (dx, dy) = ((x1 - x0).abs(), -(y1 - y0).abs());
        let (sx, sy) = (if x0 < x1 { 1 } else { -1 }, if y0 < y1 { 1 } else { -1 });
        let (mut x, mut y, mut err) = (x0, y0, dx + dy);
        loop {
            self.set(x, y, c);
            if x == x1 && y == y1 {
                break;
            }
            let e2 = 2 * err;
            if e2 >= dy {
                err += dy;
                x += sx;
            }
            if e2 <= dx {
                err += dx;
                y += sy;
            }
        }
    }
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc = !0u32;
    for b in data {
        crc ^= u32::from(*b);
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                0xedb8_8320 ^ (crc >> 1)
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

fn adler32(data: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for byte in data {
        a = (a + u32::from(*byte)) % 65_521;
        b = (b + a) % 65_521;
    }
    (b << 16) | a
}

fn png_chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    let mut body = kind.to_vec();
    body.extend_from_slice(data);
    out.extend_from_slice(&body);
    out.extend_from_slice(&crc32(&body).to_be_bytes());
}

/// Palette PNG, uncompressed ("stored" blocks): valid, readable by any decoder, no dependency.
fn encode_png(canvas: &Canvas, palette: &[[u8; 3]]) -> Vec<u8> {
    let mut raw = Vec::with_capacity((canvas.w + 1) * canvas.h);
    for row in canvas.px.chunks(canvas.w) {
        raw.push(0);
        raw.extend_from_slice(row);
    }
    let mut z = vec![0x78, 0x01];
    let mut chunks = raw.chunks(65_535).peekable();
    while let Some(block) = chunks.next() {
        z.push(u8::from(chunks.peek().is_none()));
        z.extend_from_slice(&(block.len() as u16).to_le_bytes());
        z.extend_from_slice(&(!(block.len() as u16)).to_le_bytes());
        z.extend_from_slice(block);
    }
    z.extend_from_slice(&adler32(&raw).to_be_bytes());
    let mut out = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&(canvas.w as u32).to_be_bytes());
    ihdr.extend_from_slice(&(canvas.h as u32).to_be_bytes());
    ihdr.extend_from_slice(&[8, 3, 0, 0, 0]);
    png_chunk(&mut out, b"IHDR", &ihdr);
    png_chunk(
        &mut out,
        b"PLTE",
        &palette.iter().flatten().copied().collect::<Vec<u8>>(),
    );
    png_chunk(&mut out, b"IDAT", &z);
    png_chunk(&mut out, b"IEND", &[]);
    out
}

fn mix(a: [u8; 3], b: [u8; 3], t: f64) -> [u8; 3] {
    let f = |x: u8, y: u8| (f64::from(x) + (f64::from(y) - f64::from(x)) * t).round() as u8;
    [f(a[0], b[0]), f(a[1], b[1]), f(a[2], b[2])]
}

/// Histogram and trend curve: the twelve weeks of the sales analysis.
fn draw_chart() -> (Canvas, Vec<[u8; 3]>) {
    let palette = vec![
        [250, 247, 240],
        [224, 218, 205],
        [60, 66, 84],
        [214, 150, 66],
        [92, 134, 168],
        [185, 70, 60],
    ];
    let (w, h) = (400usize, 225usize);
    let mut cv = Canvas::new(w, h, 0);
    for i in 0..5 {
        cv.rect(36, 24 + i * 38, 388, 25 + i * 38, 1);
    }
    cv.rect(36, 20, 38, 196, 2);
    cv.rect(36, 195, 388, 197, 2);
    let values = [
        18.4, 19.0, 18.9, 21.3, 22.1, 23.5, 23.0, 24.8, 26.0, 27.4, 31.9, 33.1,
    ];
    let mut tops = Vec::new();
    for (i, v) in values.iter().enumerate() {
        let x0 = 46 + i as i64 * 28;
        let top = 195 - (v / 36.0 * 170.0) as i64;
        cv.rect(x0, top, x0 + 20, 195, if i >= 10 { 3 } else { 4 });
        cv.rect(x0, top, x0 + 20, top + 2, 2);
        tops.push((x0 + 10, top));
    }
    for pair in tops.windows(2) {
        cv.line(pair[0].0, pair[0].1 - 8, pair[1].0, pair[1].1 - 8, 5);
    }
    for (x, y) in &tops {
        cv.rect(x - 2, y - 10, x + 3, y - 5, 5);
    }
    (cv, palette)
}

/// Pixel art: a row of buildings at dusk, windows lit at random (but always the same ones).
fn draw_skyline() -> (Canvas, Vec<[u8; 3]>) {
    let mut palette: Vec<[u8; 3]> = (0..12)
        .map(|i| mix([36, 30, 74], [236, 150, 98], f64::from(i) / 11.0))
        .collect();
    palette.extend_from_slice(&[
        [22, 24, 40],
        [34, 38, 60],
        [48, 52, 78],
        [255, 214, 120],
        [255, 240, 190],
        [250, 250, 245],
    ]);
    let (w, h) = (390usize, 220usize);
    let mut cv = Canvas::new(w, h, 0);
    for y in 0..h {
        let band = (y * 12 / h).min(11) as u8;
        for x in 0..w {
            cv.px[y * w + x] = band;
        }
    }
    let mut rng = Rng::new(7);
    for _ in 0..40 {
        let (x, y) = (rng.below(w as u64) as i64, rng.below(90) as i64);
        cv.set(x, y, 17);
    }
    for layer in 0..2 {
        let mut x: i64 = if layer == 0 { -6 } else { -14 };
        while x < w as i64 {
            let bw = 26 + rng.below(30) as i64;
            let top = if layer == 0 {
                110 + rng.below(50) as i64
            } else {
                60 + rng.below(80) as i64
            };
            let body = if layer == 0 { 14 } else { 13 };
            cv.rect(x, top, x + bw, h as i64, body);
            if layer == 1 {
                cv.rect(x + 3, top - 5, x + bw - 3, top, body);
                if rng.below(3) == 0 {
                    cv.rect(x + bw / 2 - 4, top - 18, x + bw / 2 + 4, top - 5, 15);
                    cv.rect(x + bw / 2 - 5, top - 20, x + bw / 2 + 5, top - 18, body);
                }
                let mut wy = top + 6;
                while wy < h as i64 - 8 {
                    let mut wx = x + 4;
                    while wx < x + bw - 5 {
                        if rng.below(100) < 46 {
                            cv.rect(
                                wx,
                                wy,
                                wx + 3,
                                wy + 4,
                                if rng.below(5) == 0 { 16 } else { 15 },
                            );
                        }
                        wx += 7;
                    }
                    wy += 9;
                }
            }
            x += bw + 2 + rng.below(4) as i64;
        }
    }
    (cv, palette)
}

/// Heat map: a wave field, to illustrate a load spread over time.
fn draw_heat() -> (Canvas, Vec<[u8; 3]>) {
    let palette: Vec<[u8; 3]> = (0..32)
        .map(|i| {
            let t = f64::from(i) / 31.0;
            if t < 0.5 {
                mix([28, 30, 70], [190, 72, 110], t * 2.0)
            } else {
                mix([190, 72, 110], [255, 226, 140], (t - 0.5) * 2.0)
            }
        })
        .collect();
    let (w, h) = (320usize, 180usize);
    let mut cv = Canvas::new(w, h, 0);
    for y in 0..h {
        for x in 0..w {
            let (fx, fy) = (x as f64 / 24.0, y as f64 / 24.0);
            let v = ((fx.sin() + (fy * 1.3).cos() + ((fx + fy) * 0.7).sin()) / 3.0 + 1.0) / 2.0;
            cv.px[y * w + x] = (v * 31.0).round().clamp(0.0, 31.0) as u8;
        }
    }
    (cv, palette)
}

/// Phone mock-up: header, three cards that stack.
fn draw_phone() -> (Canvas, Vec<[u8; 3]>) {
    let palette = vec![
        [36, 34, 52],
        [250, 247, 240],
        [234, 228, 214],
        [92, 134, 168],
        [214, 150, 66],
        [60, 66, 84],
        [127, 224, 197],
    ];
    let (w, h) = (240usize, 340usize);
    let mut cv = Canvas::new(w, h, 0);
    cv.rect(30, 8, 210, 332, 5);
    cv.rect(34, 14, 206, 326, 1);
    cv.rect(34, 14, 206, 40, 3);
    cv.rect(44, 24, 100, 30, 1);
    cv.rect(176, 22, 196, 32, 4);
    for i in 0..3 {
        let y = 52 + i * 90;
        cv.rect(44, y, 196, y + 80, 2);
        cv.rect(44, y, 196, y + 2, 5);
        cv.rect(52, y + 10, 100 + (i % 2) * 30, y + 18, 5);
        cv.rect(52, y + 26, 180, y + 30, 0);
        cv.rect(52, y + 36, 160 - i * 14, y + 40, 0);
        cv.rect(52, y + 56, 92, y + 70, if i == 1 { 6 } else { 4 });
    }
    (cv, palette)
}

const DETAIL_CSV: &str = "region,product,amount_w10,amount_w11\nnorth,subscription,7210.40,8032.10\nnorth,addon,910.00,1012.00\nsouth,subscription,8802.15,11820.60\nsouth,addon,1000.00,1300.00\nwest,subscription,8493.00,8607.70\nwest,addon,1000.00,1100.00\n";

/// Demo media: bytes and description. Stable ids, content drawn or written by the code, never read.
pub(crate) fn demo_media(id: &str) -> Option<(MediaRef, Vec<u8>)> {
    demo_media_cache().get(id).cloned()
}

/// The bytes of a demo media, without a copy (the picture of a demo image deliverable).
pub(crate) fn demo_media_bytes(id: &str) -> Option<&'static [u8]> {
    demo_media_cache()
        .get(id)
        .map(|(_, bytes)| bytes.as_slice())
}

fn demo_media_cache() -> &'static std::collections::HashMap<&'static str, (MediaRef, Vec<u8>)> {
    use std::collections::HashMap;
    use std::sync::OnceLock;
    static CACHE: OnceLock<HashMap<&'static str, (MediaRef, Vec<u8>)>> = OnceLock::new();
    CACHE.get_or_init(|| {
        let image = |id: &'static str, name: &str, drawn: (Canvas, Vec<[u8; 3]>)| {
            let bytes = encode_png(&drawn.0, &drawn.1);
            let media = MediaRef {
                id: id.to_string(),
                mime: "image/png".to_string(),
                size: bytes.len() as u64,
                sha256: Some(shelltown_core::fingerprint::sha256_hex(&bytes)),
                name: Some(name.to_string()),
                width: Some(drawn.0.w as u64),
                height: Some(drawn.0.h as u64),
                origin: MediaRefOrigin::Simulation,
                expires_at: None,
            };
            (id, (media, bytes))
        };
        let text = |id: &'static str, name: &str, body: &str| {
            let bytes = body.as_bytes().to_vec();
            let media = MediaRef {
                id: id.to_string(),
                mime: "text/plain".to_string(),
                size: bytes.len() as u64,
                sha256: Some(shelltown_core::fingerprint::sha256_hex(&bytes)),
                name: Some(name.to_string()),
                width: None,
                height: None,
                origin: MediaRefOrigin::Simulation,
                expires_at: None,
            };
            (id, (media, bytes))
        };
        HashMap::from([
            image("med_demo_chart", "sales.png", draw_chart()),
            image("med_demo_skyline", "preview.png", draw_skyline()),
            image("med_demo_heat", "charge.png", draw_heat()),
            image("med_demo_phone", "preview.png", draw_phone()),
            text("med_demo_detail_csv", "week-11-detail.csv", DETAIL_CSV),
        ])
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demo::conversations::{B, DEMO_SCENARIOS};

    fn png_chunks(bytes: &[u8]) -> Vec<(String, Vec<u8>)> {
        assert_eq!(
            &bytes[..8],
            &[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a]
        );
        let mut at = 8;
        let mut out = Vec::new();
        while at < bytes.len() {
            let len = u32::from_be_bytes(bytes[at..at + 4].try_into().unwrap()) as usize;
            let kind = String::from_utf8(bytes[at + 4..at + 8].to_vec()).unwrap();
            let body = bytes[at + 8..at + 8 + len].to_vec();
            let crc = u32::from_be_bytes(bytes[at + 8 + len..at + 12 + len].try_into().unwrap());
            assert_eq!(crc, crc32(&bytes[at + 4..at + 8 + len]), "CRC of {kind}");
            out.push((kind, body));
            at += 12 + len;
        }
        out
    }

    #[test]
    fn generated_images_are_valid_pngs_and_match_their_references() {
        for id in [
            "med_demo_chart",
            "med_demo_skyline",
            "med_demo_heat",
            "med_demo_phone",
        ] {
            let (media, bytes) = demo_media(id).unwrap_or_else(|| panic!("{id}"));
            assert_eq!(media.mime, "image/png");
            assert_eq!(media.size as usize, bytes.len());
            assert!(bytes.len() < 400_000, "{id}: {} bytes", bytes.len());
            let chunks = png_chunks(&bytes);
            assert_eq!(
                chunks.iter().map(|c| c.0.as_str()).collect::<Vec<_>>(),
                ["IHDR", "PLTE", "IDAT", "IEND"]
            );
            let ihdr = &chunks[0].1;
            assert_eq!(
                u32::from_be_bytes(ihdr[0..4].try_into().unwrap()) as u64,
                media.width.unwrap()
            );
            assert_eq!(
                u32::from_be_bytes(ihdr[4..8].try_into().unwrap()) as u64,
                media.height.unwrap()
            );
            // The zlib stream is well formed: header, stored blocks, Adler-32 of what they contain.
            let z = &chunks[2].1;
            assert_eq!(&z[..2], &[0x78, 0x01]);
            let (mut at, mut raw) = (2, Vec::new());
            loop {
                let last = z[at] == 1;
                let len = u16::from_le_bytes([z[at + 1], z[at + 2]]) as usize;
                assert_eq!(u16::from_le_bytes([z[at + 3], z[at + 4]]), !(len as u16));
                raw.extend_from_slice(&z[at + 5..at + 5 + len]);
                at += 5 + len;
                if last {
                    break;
                }
            }
            assert_eq!(
                u32::from_be_bytes(z[at..at + 4].try_into().unwrap()),
                adler32(&raw)
            );
            assert_eq!(
                raw.len() as u64,
                (media.width.unwrap() + 1) * media.height.unwrap()
            );
        }
        assert!(demo_media("med_demo_unknown").is_none());
        // Every media cited by a run exists.
        for scenario in &DEMO_SCENARIOS {
            for step in scenario.steps {
                for b in step.blocks {
                    if let B::Img(id, _) | B::File(_, id) = b {
                        assert!(demo_media(id).is_some(), "{id}");
                    }
                }
            }
        }
    }
}
