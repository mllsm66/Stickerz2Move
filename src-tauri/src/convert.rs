//! Converts WhatsApp stickers (WebP) into files Signal's sticker pack creator accepts.
//!
//! Signal limits: static = PNG or WebP, animated = APNG, at most 300 KB,
//! animations at most 3 s, stickers are shown at 512 × 512 px.

use std::collections::HashSet;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::{Cursor, Read};
use std::path::Path;

use exoquant::{generate_palette, Color, Histogram, Remapper, SimpleColorSpace};
use image::codecs::webp::WebPDecoder;
use image::{imageops, AnimationDecoder, DynamicImage, ImageDecoder, Limits, RgbaImage};

/// Signal's per-sticker limit. Kept in decimal so we stay below it whichever way it is counted.
pub const MAX_BYTES: usize = 300_000;
pub const SIZE: u32 = 512;
pub const MAX_ANIM_MS: u32 = 3000;

// Limits against hostile or broken ZIP files.
const MAX_ENTRY_BYTES: u64 = 16 * 1024 * 1024;
const MAX_ENTRIES: usize = 20_000;
const MAX_STICKERS: usize = 5_000;
const MAX_FRAMES: usize = 1_000;

pub type Res<T> = Result<T, String>;

/// Reads every sticker file from a WhatsApp chat export, in chat order, without duplicates.
/// Returns the stickers and the number of duplicates skipped.
pub fn read_zip(path: &Path) -> Res<(Vec<Vec<u8>>, usize)> {
    let file = std::fs::File::open(path).map_err(|e| format!("Datei lässt sich nicht öffnen: {e}"))?;
    let mut zip = zip::ZipArchive::new(file).map_err(|_| "Das ist keine gültige ZIP-Datei.".to_string())?;
    if zip.len() > MAX_ENTRIES {
        return Err("Die ZIP-Datei enthält zu viele Einträge.".into());
    }
    let mut names: Vec<String> = zip
        .file_names()
        .filter_map(|n| n.ok().map(|n| n.into_owned()))
        .filter(|n| n.to_ascii_lowercase().ends_with(".webp"))
        .collect();
    names.sort(); // WhatsApp numbers the files in chat order
    let mut seen = HashSet::new();
    let (mut out, mut dupes) = (Vec::new(), 0);
    for name in names {
        let mut entry = zip.by_name(&name).map_err(|e| e.to_string())?;
        if entry.size() > MAX_ENTRY_BYTES {
            continue;
        }
        let mut data = Vec::new();
        // size() comes from the archive and can lie, so cap the read as well.
        entry.by_ref().take(MAX_ENTRY_BYTES + 1).read_to_end(&mut data).map_err(|e| e.to_string())?;
        if data.len() as u64 > MAX_ENTRY_BYTES || !is_webp(&data) {
            continue;
        }
        let mut h = DefaultHasher::new();
        data.hash(&mut h);
        if !seen.insert(h.finish()) {
            dupes += 1;
            continue;
        }
        out.push(data);
        if out.len() >= MAX_STICKERS {
            break;
        }
    }
    Ok((out, dupes))
}

fn is_webp(d: &[u8]) -> bool {
    d.len() > 16 && &d[0..4] == b"RIFF" && &d[8..12] == b"WEBP"
}

pub struct Frame {
    pub img: RgbaImage,
    pub ms: u32,
}

fn limits() -> Limits {
    let mut l = Limits::default();
    l.max_image_width = Some(4096);
    l.max_image_height = Some(4096);
    l.max_alloc = Some(1024 * 1024 * 1024);
    l
}

/// Decodes a WebP into full 512 × 512 frames (one frame for a still sticker).
pub fn decode(data: &[u8]) -> Res<Vec<Frame>> {
    let bad = |_| "Sticker lässt sich nicht lesen.".to_string();
    let mut dec = WebPDecoder::new(Cursor::new(data)).map_err(bad)?;
    dec.set_limits(limits()).map_err(bad)?;
    if !dec.has_animation() {
        let img = DynamicImage::from_decoder(dec).map_err(bad)?.into_rgba8();
        return Ok(vec![Frame { img: fit(img), ms: 0 }]);
    }
    let mut frames = Vec::new();
    for f in dec.into_frames() {
        let f = f.map_err(bad)?;
        let (n, d) = f.delay().numer_denom_ms();
        let ms = if d == 0 { 0 } else { n / d };
        // Browsers show very short delays as 100 ms; do the same so timing matches WhatsApp.
        let ms = if ms <= 10 { 100 } else { ms };
        frames.push(Frame { img: fit(f.into_buffer()), ms });
        if frames.len() > MAX_FRAMES {
            return Err("Sticker hat zu viele Einzelbilder.".into());
        }
    }
    if frames.is_empty() {
        return Err("Sticker ist leer.".into());
    }
    Ok(frames)
}

/// Scales to fit 512 × 512 and centres on a transparent canvas.
fn fit(img: RgbaImage) -> RgbaImage {
    let (w, h) = img.dimensions();
    if w == SIZE && h == SIZE {
        return img;
    }
    let scale = SIZE as f32 / w.max(h) as f32;
    let (nw, nh) = (((w as f32 * scale).round() as u32).max(1), ((h as f32 * scale).round() as u32).max(1));
    // Resize premultiplied, otherwise transparent pixels bleed dark fringes into the edges.
    let mut pre = img;
    for p in pre.pixels_mut() {
        let a = p[3] as u32;
        for c in 0..3 {
            p[c] = ((p[c] as u32 * a + 127) / 255) as u8;
        }
    }
    let mut scaled = imageops::resize(&pre, nw, nh, imageops::FilterType::Lanczos3);
    for p in scaled.pixels_mut() {
        let a = p[3] as u32;
        for c in 0..3 {
            p[c] = if a == 0 { 0 } else { ((p[c] as u32 * 255 + a / 2) / a).min(255) as u8 };
        }
    }
    let mut canvas = RgbaImage::new(SIZE, SIZE);
    imageops::overlay(&mut canvas, &scaled, ((SIZE - nw) / 2) as i64, ((SIZE - nh) / 2) as i64);
    canvas
}

pub struct Output {
    pub bytes: Vec<u8>,
    pub ext: &'static str,
}

/// Still sticker: keeps the original WebP when it already fits (best quality), otherwise re-encodes.
pub fn encode_still(original: Option<&[u8]>, img: &RgbaImage) -> Res<Output> {
    if let Some(o) = original {
        if let Some(stripped) = strip_webp_metadata(o) {
            let fits = stripped.len() <= MAX_BYTES
                && image::load_from_memory(&stripped).map(|i| i.width() == SIZE && i.height() == SIZE).unwrap_or(false);
            if fits {
                return Ok(Output { bytes: stripped, ext: "webp" });
            }
        }
    }
    let mut webp = Vec::new();
    image::codecs::webp::WebPEncoder::new_lossless(&mut webp)
        .encode(img.as_raw(), SIZE, SIZE, image::ExtendedColorType::Rgba8)
        .map_err(|e| e.to_string())?;
    if webp.len() <= MAX_BYTES {
        return Ok(Output { bytes: webp, ext: "webp" });
    }
    for colors in [256, 128, 64] {
        let png = encode_apng(&[img.clone()], &[0], Some(colors))?;
        if png.len() <= MAX_BYTES {
            return Ok(Output { bytes: png, ext: "png" });
        }
    }
    Err("Standbild wird auch stark reduziert nicht klein genug.".into())
}

/// The frame with the most visible pixels makes the best still image.
pub fn best_still(frames: &[Frame]) -> &RgbaImage {
    &frames.iter().max_by_key(|f| f.img.pixels().filter(|p| p[3] > 0).count()).unwrap().img
}

/// Removes EXIF/XMP chunks (sticker pack metadata) from a WebP. None if the file is not plain RIFF.
pub fn strip_webp_metadata(d: &[u8]) -> Option<Vec<u8>> {
    if !is_webp(d) {
        return None;
    }
    let mut out = Vec::with_capacity(d.len());
    out.extend_from_slice(b"RIFF\0\0\0\0WEBP");
    let mut i = 12;
    while i + 8 <= d.len() {
        let id = &d[i..i + 4];
        let len = u32::from_le_bytes(d[i + 4..i + 8].try_into().ok()?) as usize;
        let end = i.checked_add(8 + len + (len & 1))?;
        if end > d.len() + (len & 1) {
            return None;
        }
        let end = end.min(d.len());
        if id != b"EXIF" && id != b"XMP " {
            let start = out.len();
            out.extend_from_slice(&d[i..end]);
            if id == b"VP8X" && len >= 1 {
                out[start + 8] &= !(0x08 | 0x04); // clear EXIF and XMP flags
            }
        }
        i = end;
    }
    let riff = (out.len() - 8) as u32;
    out[4..8].copy_from_slice(&riff.to_le_bytes());
    Some(out)
}

pub struct Animated {
    pub bytes: Vec<u8>,
    /// What had to be reduced, in plain words; empty when nothing was lost.
    pub changes: Vec<String>,
}

/// Tries ever stronger reductions until the APNG fits Signal's limits.
/// None means it cannot be made small enough at all.
pub fn encode_animated(frames: &[Frame]) -> Res<Option<Animated>> {
    let total: u32 = frames.iter().map(|f| f.ms).sum();
    let mut changes = Vec::new();
    // Too long: speed it up instead of cutting it, so the loop stays intact.
    let delays: Vec<u32> = if total > MAX_ANIM_MS {
        changes.push(format!("schneller abgespielt ({} s statt {} s)", de_secs(MAX_ANIM_MS), de_secs(total)));
        frames.iter().map(|f| (f.ms as u64 * MAX_ANIM_MS as u64 / total as u64).max(10) as u32).collect()
    } else {
        frames.iter().map(|f| f.ms).collect()
    };
    let imgs: Vec<RgbaImage> = frames.iter().map(|f| clean_alpha(&f.img)).collect();

    // (colours, keep every n-th frame); best quality first.
    const LADDER: [(Option<usize>, usize); 11] = [
        (None, 1),
        (Some(256), 1),
        (Some(128), 1),
        (Some(256), 2),
        (Some(128), 2),
        (Some(64), 2),
        (Some(128), 3),
        (Some(64), 3),
        (Some(64), 4),
        (Some(32), 4),
        (Some(32), 6),
    ];
    // Indexed frames depend only on the colour count, so compute them once per count.
    let mut indexed: Vec<(usize, Vec<Color>, Vec<Vec<u8>>)> = Vec::new();
    // Last failed size per colour count; size shrinks roughly with the frame step, so hopeless
    // steps can be skipped without encoding them.
    let mut failed: Vec<(Option<usize>, usize, usize)> = Vec::new();
    for (colors, step) in LADDER {
        if step > 1 && imgs.len() / step < 2 {
            continue;
        }
        if let Some((_, s, size)) = failed.iter().find(|(c, _, _)| *c == colors) {
            if size * s / step > MAX_BYTES * 5 / 4 {
                continue;
            }
        }
        let bytes = match colors {
            None => {
                let (fr, de) = drop_frames(&imgs, &delays, step);
                encode_apng(&fr, &de, None)?
            }
            Some(c) => {
                if !indexed.iter().any(|(n, _, _)| *n == c) {
                    let pal = palette_for(&imgs, c);
                    let idx = index_frames(&imgs, &pal);
                    indexed.push((c, pal, idx));
                }
                let (_, pal, idx) = indexed.iter().find(|(n, _, _)| *n == c).unwrap();
                let (fr, de) = drop_frames(idx, &delays, step);
                write_apng_indexed(&fr, &de, pal)?
            }
        };
        if bytes.len() <= MAX_BYTES {
            if let Some(c) = colors {
                changes.push(format!("{c} Farben"));
            }
            if step > 1 {
                changes.push(format!("nur jedes {step}. Bild"));
            }
            return Ok(Some(Animated { bytes, changes }));
        }
        failed.retain(|(c, _, _)| *c != colors);
        failed.push((colors, step, bytes.len()));
    }
    Ok(None)
}

/// Fully transparent pixels all become (0,0,0,0) so equal-looking frames compare equal.
fn clean_alpha(img: &RgbaImage) -> RgbaImage {
    let mut img = img.clone();
    for p in img.pixels_mut() {
        if p[3] == 0 {
            p.0 = [0; 4];
        }
    }
    img
}

/// Keeps every `step`-th frame; dropped frames add their time to the kept one.
fn drop_frames<T: Clone>(imgs: &[T], delays: &[u32], step: usize) -> (Vec<T>, Vec<u32>) {
    imgs.chunks(step)
        .zip(delays.chunks(step))
        .map(|(f, d)| (f[0].clone(), d.iter().sum::<u32>()))
        .unzip()
}

/// Encodes an APNG (or a plain PNG for one frame). `colors` = None keeps full colour.
pub fn encode_apng(imgs: &[RgbaImage], delays: &[u32], colors: Option<usize>) -> Res<Vec<u8>> {
    match colors {
        None => {
            let frames: Vec<Vec<[u8; 4]>> = imgs.iter().map(|i| i.pixels().map(|p| p.0).collect()).collect();
            write_apng(&frames, delays, png::ColorType::Rgba, None, |p| p[3], [0; 4], |p, out| out.extend_from_slice(p))
        }
        Some(c) => {
            let pal = palette_for(imgs, c);
            write_apng_indexed(&index_frames(imgs, &pal), delays, &pal)
        }
    }
}

/// One palette for all frames (APNG frames share it). Last entry is reserved for full transparency.
fn palette_for(imgs: &[RgbaImage], colors: usize) -> Vec<Color> {
    let mut hist = Histogram::new();
    // Sampling keeps this fast on long animations without visibly changing the palette.
    let stride = (imgs.len() * (SIZE * SIZE) as usize / 2_000_000).max(1);
    hist.extend(
        imgs.iter()
            .flat_map(|i| i.pixels())
            .step_by(stride)
            .filter(|p| p[3] > 0)
            .map(|p| Color::new(p[0], p[1], p[2], p[3])),
    );
    let mut pal = if hist.iter().next().is_none() {
        Vec::new()
    } else {
        let cs = SimpleColorSpace::default();
        let pal = generate_palette(&hist, &cs, &exoquant::optimizer::KMeans, colors - 1);
        exoquant::optimizer::Optimizer::optimize_palette(&exoquant::optimizer::KMeans, &cs, &pal, &hist, 8)
    };
    pal.push(Color::new(0, 0, 0, 0));
    pal
}

/// Maps every frame onto the shared palette; fully transparent pixels get the reserved last entry.
fn index_frames(imgs: &[RgbaImage], pal: &[Color]) -> Vec<Vec<u8>> {
    use rayon::prelude::*;
    let cs = SimpleColorSpace::default();
    let remap = Remapper::new(pal, &cs, &exoquant::ditherer::None);
    let clear = (pal.len() - 1) as u8;
    imgs.par_iter()
        .map(|img| {
            let px: Vec<Color> = img.pixels().map(|p| Color::new(p[0], p[1], p[2], p[3])).collect();
            let mut idx = remap.remap(&px, SIZE as usize);
            for (i, p) in img.pixels().enumerate() {
                if p[3] == 0 {
                    idx[i] = clear;
                }
            }
            idx
        })
        .collect()
}

fn write_apng_indexed(frames: &[Vec<u8>], delays: &[u32], pal: &[Color]) -> Res<Vec<u8>> {
    let clear = (pal.len() - 1) as u8;
    let alphas: Vec<u8> = pal.iter().map(|c| c.a).collect();
    let plte: Vec<u8> = pal.iter().flat_map(|c| [c.r, c.g, c.b]).collect();
    write_apng(frames, delays, png::ColorType::Indexed, Some((plte, alphas.clone())), |p| alphas[*p as usize], clear, |p, out| out.push(*p))
}

/// Writes frames as APNG. Later frames only store the rectangle that changed, and where possible
/// leave unchanged pixels transparent ("blend over"), which compresses much better.
fn write_apng<P: Copy + PartialEq>(
    frames: &[Vec<P>],
    delays: &[u32],
    color: png::ColorType,
    palette: Option<(Vec<u8>, Vec<u8>)>,
    alpha: impl Fn(&P) -> u8,
    clear: P,
    push: impl Fn(&P, &mut Vec<u8>),
) -> Res<Vec<u8>> {
    let err = |e: png::EncodingError| e.to_string();
    let w = SIZE as usize;
    // Merge identical consecutive frames; this loses nothing.
    let mut list: Vec<(&Vec<P>, u32)> = Vec::new();
    for (f, d) in frames.iter().zip(delays) {
        match list.last_mut() {
            Some((prev, pd)) if prev.as_slice() == f.as_slice() => *pd += d,
            _ => list.push((f, *d)),
        }
    }
    let mut out = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut out, SIZE, SIZE);
        enc.set_color(color);
        enc.set_depth(png::BitDepth::Eight);
        enc.set_deflate_compression(png::DeflateCompression::Level(9));
        // Palette images compress best unfiltered (measured on real stickers); RGBA likes adaptive.
        enc.set_filter(if color == png::ColorType::Indexed { png::Filter::NoFilter } else { png::Filter::Adaptive });
        if let Some((plte, trns)) = palette {
            enc.set_palette(plte);
            enc.set_trns(trns);
        }
        let animated = list.len() > 1;
        if animated {
            enc.set_animated(list.len() as u32, 0).map_err(err)?; // 0 = loop forever
        }
        let mut wr = enc.write_header().map_err(err)?;
        let mut data = Vec::new();
        for (i, (f, d)) in list.iter().enumerate() {
            data.clear();
            if i == 0 || !animated {
                f.iter().for_each(|p| push(p, &mut data));
                if animated {
                    wr.set_frame_delay(*d as u16, 1000).map_err(err)?;
                    wr.set_blend_op(png::BlendOp::Source).map_err(err)?;
                    wr.set_dispose_op(png::DisposeOp::None).map_err(err)?;
                }
                wr.write_image_data(&data).map_err(err)?;
                continue;
            }
            let prev = list[i - 1].0;
            let (mut x0, mut y0, mut x1, mut y1) = (w, w, 0, 0);
            let mut over_ok = true;
            for (k, (a, b)) in f.iter().zip(prev.iter()).enumerate() {
                if a != b {
                    let (x, y) = (k % w, k / w);
                    x0 = x0.min(x);
                    y0 = y0.min(y);
                    x1 = x1.max(x);
                    y1 = y1.max(y);
                    // "Over" only reproduces the new pixel if it is opaque or drawn on empty space.
                    over_ok &= alpha(a) == 255 || alpha(b) == 0;
                }
            }
            let (fw, fh) = (x1 - x0 + 1, y1 - y0 + 1);
            for y in y0..=y1 {
                for x in x0..=x1 {
                    let k = y * w + x;
                    let p = if over_ok && f[k] == prev[k] { &clear } else { &f[k] };
                    push(p, &mut data);
                }
            }
            wr.set_frame_position(0, 0).map_err(err)?;
            wr.set_frame_dimension(fw as u32, fh as u32).map_err(err)?;
            wr.set_frame_position(x0 as u32, y0 as u32).map_err(err)?;
            wr.set_frame_delay(*d as u16, 1000).map_err(err)?;
            wr.set_blend_op(if over_ok { png::BlendOp::Over } else { png::BlendOp::Source }).map_err(err)?;
            wr.set_dispose_op(png::DisposeOp::None).map_err(err)?;
            wr.write_image_data(&data).map_err(err)?;
        }
        wr.finish().map_err(err)?;
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::codecs::png::PngDecoder;

    /// A moving opaque square plus a half-transparent one on a transparent background.
    fn synthetic(n: usize) -> Vec<RgbaImage> {
        (0..n)
            .map(|i| {
                let mut img = RgbaImage::new(SIZE, SIZE);
                for y in 100..200 {
                    for x in (50 + i as u32 * 7)..(150 + i as u32 * 7) {
                        img.put_pixel(x, y, image::Rgba([200, (i * 20) as u8, 40, 255]));
                    }
                }
                for y in 300..340 {
                    for x in 300..(340 + i as u32) {
                        img.put_pixel(x, y, image::Rgba([10, 90, 250, 128]));
                    }
                }
                img
            })
            .collect()
    }

    fn decode_apng(bytes: &[u8]) -> (Vec<RgbaImage>, u32) {
        let dec = PngDecoder::new(Cursor::new(bytes)).unwrap();
        let plays = 0;
        let frames: Vec<RgbaImage> =
            dec.apng().unwrap().into_frames().map(|f| f.unwrap().into_buffer()).collect();
        (frames, plays)
    }

    #[test]
    fn full_colour_apng_round_trips_exactly() {
        let imgs = synthetic(6);
        let bytes = encode_apng(&imgs, &[100; 6], None).unwrap();
        let (back, _) = decode_apng(&bytes);
        assert_eq!(back.len(), 6);
        for (a, b) in imgs.iter().zip(&back) {
            assert!(a == b, "frame differs after round trip");
        }
        // loops forever: acTL num_plays == 0
        let pos = bytes.windows(4).position(|w| w == b"acTL").unwrap();
        assert_eq!(&bytes[pos + 8..pos + 12], &[0, 0, 0, 0]);
    }

    #[test]
    fn indexed_apng_keeps_shape_and_transparency() {
        let imgs = synthetic(5);
        let bytes = encode_apng(&imgs, &[80; 5], Some(16)).unwrap();
        let (back, _) = decode_apng(&bytes);
        assert_eq!(back.len(), 5);
        for (a, b) in imgs.iter().zip(&back) {
            for (p, q) in a.pixels().zip(b.pixels()) {
                assert_eq!(p[3] == 0, q[3] == 0, "transparency changed");
                assert!((p[3] as i32 - q[3] as i32).abs() < 40);
            }
        }
    }

    #[test]
    fn long_animation_is_sped_up_to_three_seconds() {
        let frames: Vec<Frame> = synthetic(10).into_iter().map(|img| Frame { img, ms: 500 }).collect();
        let a = encode_animated(&frames).unwrap().unwrap();
        assert!(a.bytes.len() <= MAX_BYTES);
        assert!(a.changes[0].contains("schneller"));
        let dec = PngDecoder::new(Cursor::new(&a.bytes)).unwrap();
        let total: u32 = dec
            .apng()
            .unwrap()
            .into_frames()
            .map(|f| {
                let (n, d) = f.unwrap().delay().numer_denom_ms();
                n / d
            })
            .sum();
        assert!(total <= MAX_ANIM_MS, "total {total}");
    }

    #[test]
    fn strip_metadata_removes_exif_and_keeps_image() {
        let img = synthetic(1).remove(0);
        let mut webp = Vec::new();
        image::codecs::webp::WebPEncoder::new_lossless(&mut webp)
            .encode(img.as_raw(), SIZE, SIZE, image::ExtendedColorType::Rgba8)
            .unwrap();
        // Wrap as VP8X + EXIF + VP8L like WhatsApp does.
        let vp8l = &webp[12..];
        let exif = b"{\"sticker-pack-name\":\"x\"}";
        let mut d = b"RIFF\0\0\0\0WEBPVP8X".to_vec();
        d.extend_from_slice(&10u32.to_le_bytes());
        d.extend_from_slice(&[0x18, 0, 0, 0]); // alpha + EXIF flags
        d.extend_from_slice(&(SIZE - 1).to_le_bytes()[..3]);
        d.extend_from_slice(&(SIZE - 1).to_le_bytes()[..3]);
        d.extend_from_slice(vp8l);
        d.extend_from_slice(b"EXIF");
        d.extend_from_slice(&(exif.len() as u32).to_le_bytes());
        d.extend_from_slice(exif);
        if exif.len() % 2 == 1 {
            d.push(0);
        }
        let n = (d.len() - 8) as u32;
        d[4..8].copy_from_slice(&n.to_le_bytes());
        let s = strip_webp_metadata(&d).unwrap();
        assert!(!s.windows(4).any(|w| w == b"EXIF"));
        assert_eq!(image::load_from_memory(&s).unwrap().into_rgba8(), img);
        let out = encode_still(Some(&d), &img).unwrap();
        assert_eq!(out.ext, "webp");
        assert!(!out.bytes.windows(4).any(|w| w == b"EXIF"));
    }

    #[test]
    fn fit_centres_small_images() {
        let img = RgbaImage::from_pixel(320, 160, image::Rgba([255, 0, 0, 255]));
        let f = fit(img);
        assert_eq!(f.dimensions(), (SIZE, SIZE));
        assert_eq!(f.get_pixel(256, 256)[3], 255);
        assert_eq!(f.get_pixel(256, 10)[3], 0);
    }

    #[test]
    fn fixture_animated_webp_decodes() {
        let d = include_bytes!("../tests/fixtures/animated.webp");
        let frames = decode(d).unwrap();
        assert!(frames.len() > 1);
        assert!(frames.iter().all(|f| f.img.dimensions() == (SIZE, SIZE)));
        let a = encode_animated(&frames).unwrap().unwrap();
        assert!(a.bytes.len() <= MAX_BYTES);
    }

    #[test]
    fn read_zip_skips_duplicates_and_non_stickers() {
        use std::io::Write;
        let webp = include_bytes!("../tests/fixtures/animated.webp");
        let path = std::env::temp_dir().join("stickerz2move-test.zip");
        let mut z = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
        let opt = zip::write::SimpleFileOptions::default();
        for (name, data) in [
            ("00000002-STICKER.webp", &webp[..]),
            ("00000003-STICKER.webp", &webp[..]), // same sticker sent twice
            ("../../evil.webp", b"RIFF0000WEBPnot really an image"),
            ("_chat.txt", b"hallo"),
            ("bild.WEBP", b"no riff header at all"),
        ] {
            z.start_file(name, opt).unwrap();
            z.write_all(data).unwrap();
        }
        z.finish().unwrap();
        let (stickers, dupes) = read_zip(&path).unwrap();
        // The bogus "../../evil.webp" passes the header check but is only kept in memory and later
        // fails to decode; it is never written anywhere under its name.
        assert_eq!(stickers.len(), 2);
        assert_eq!(dupes, 1);
        assert!(decode(&stickers[0]).is_err() || decode(&stickers[1]).is_err());
        std::fs::remove_file(path).ok();
    }

    /// Run with: STICKER_ZIP=/path/export.zip cargo test --release -- --ignored --nocapture
    #[test]
    #[ignore]
    fn real_export() {
        let path = std::env::var("STICKER_ZIP").expect("STICKER_ZIP");
        let (stickers, dupes) = read_zip(Path::new(&path)).unwrap();
        println!("{} stickers, {} duplicates", stickers.len(), dupes);
        let out = std::env::var("STICKER_OUT").ok();
        for (i, s) in stickers.iter().enumerate() {
            let t = std::time::Instant::now();
            let frames = decode(s).unwrap();
            if frames.len() == 1 {
                let o = encode_still(Some(s), &frames[0].img).unwrap();
                println!("{i}: still {} KB .{} ({:?})", o.bytes.len() / 1000, o.ext, t.elapsed());
                if let Some(dir) = &out {
                    std::fs::write(format!("{dir}/{i}.{}", o.ext), &o.bytes).unwrap();
                }
            } else {
                let total: u32 = frames.iter().map(|f| f.ms).sum();
                match encode_animated(&frames).unwrap() {
                    Some(a) => {
                        println!("{i}: anim {} frames {total} ms -> {} KB {:?} ({:?})", frames.len(), a.bytes.len() / 1000, a.changes, t.elapsed());
                        if let Some(dir) = &out {
                            std::fs::write(format!("{dir}/{i}.png"), &a.bytes).unwrap();
                        }
                    }
                    None => println!("{i}: anim {} frames: does not fit ({:?})", frames.len(), t.elapsed()),
                }
            }
        }
    }
}


/// "4,3" – seconds with one decimal and a German comma.
fn de_secs(ms: u32) -> String {
    format!("{:.1}", ms as f32 / 1000.0).replace('.', ",")
}
