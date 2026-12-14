//! Decoding originals into RGB at (roughly) the size we need.
//!
//! Speed tricks, in order of impact:
//! 1. JPEG DCT scaling: `jpeg-decoder` can decode at 1/2, 1/4 or 1/8 size
//!    directly, skipping most of the IDCT work. A 24 MP JPEG at 1/8 is ~20x faster.
//! 2. RAW files are never developed: we pull the largest embedded JPEG preview
//!    out of the file and DCT-scale that.
//! 3. Only a final small box-filter resize happens in our own code.

use crate::image_buf::Rgb8;
use anyhow::{anyhow, bail, Context, Result};
use shoebox_core::AssetKind;
use std::path::Path;

/// A decoded image plus the dimensions of the source it came from.
pub struct Decoded {
    pub image: Rgb8,
    pub source_w: u32,
    pub source_h: u32,
}

/// Decode `path` so that it fits in `max` x `max` (before orientation is applied).
/// `bytes` may be passed if the file was already read.
pub fn decode_fit(path: &Path, kind: AssetKind, max: usize, bytes: Option<&[u8]>) -> Result<Decoded> {
    let owned;
    let data = match bytes {
        Some(b) => b,
        None => {
            owned = std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
            &owned
        }
    };
    match kind {
        AssetKind::Jpeg => jpeg_fit(data, max),
        AssetKind::Raw => raw_fit(path, data, max),
        AssetKind::Png | AssetKind::Tiff | AssetKind::Webp | AssetKind::Other => generic_fit(data, max),
        AssetKind::Heic => bail!("HEIC decoding is not supported yet"),
    }
}

/// Decode a JPEG using DCT scaling to the smallest size >= `max`, then box-resize.
pub fn jpeg_fit(data: &[u8], max: usize) -> Result<Decoded> {
    let mut dec = jpeg_decoder::Decoder::new(data);
    dec.read_info().context("reading JPEG header")?;
    let info = dec.info().ok_or_else(|| anyhow!("no JPEG info"))?;
    let (sw, sh) = (info.width as u32, info.height as u32);
    let (tw, th) = crate::image_buf::fit(sw as usize, sh as usize, max);
    if tw as u32 >= sw && th as u32 >= sh && sw as usize * sh as usize > 4_000_000 {
        // Full-size decode of a big image: zune-jpeg is noticeably faster.
        if let Ok(img) = zune_full(data) {
            return Ok(Decoded { image: img, source_w: sw, source_h: sh });
        }
    }
    let (dw, dh) = dec.scale(tw as u16, th as u16).context("scaling JPEG")?;
    let pixels = dec.decode().context("decoding JPEG")?;
    let info = dec.info().ok_or_else(|| anyhow!("no JPEG info"))?;
    let rgb = match info.pixel_format {
        jpeg_decoder::PixelFormat::RGB24 => pixels,
        jpeg_decoder::PixelFormat::L8 => pixels.iter().flat_map(|&v| [v, v, v]).collect(),
        jpeg_decoder::PixelFormat::L16 => pixels.chunks_exact(2).flat_map(|v| [v[0], v[0], v[0]]).collect(),
        jpeg_decoder::PixelFormat::CMYK32 => pixels
            .chunks_exact(4)
            .flat_map(|p| {
                // Adobe CMYK JPEGs are stored inverted.
                let k = p[3] as u32;
                [(p[0] as u32 * k / 255) as u8, (p[1] as u32 * k / 255) as u8, (p[2] as u32 * k / 255) as u8]
            })
            .collect(),
    };
    let img = Rgb8::new(dw as usize, dh as usize, rgb);
    let img = if img.w > tw || img.h > th { img.resize_exact(tw, th) } else { img };
    Ok(Decoded { image: img, source_w: sw, source_h: sh })
}

fn zune_full(data: &[u8]) -> Result<Rgb8> {
    use zune_core::bytestream::ZCursor;
    use zune_core::colorspace::ColorSpace;
    use zune_core::options::DecoderOptions;
    let opts = DecoderOptions::default().jpeg_set_out_colorspace(ColorSpace::RGB);
    let mut dec = zune_jpeg::JpegDecoder::new_with_options(ZCursor::new(data), opts);
    let px = dec.decode().map_err(|e| anyhow!("zune: {e:?}"))?;
    let info = dec.info().ok_or_else(|| anyhow!("no info"))?;
    let (w, h) = (info.width as usize, info.height as usize);
    if px.len() != w * h * 3 {
        bail!("unexpected zune output size");
    }
    Ok(Rgb8::new(w, h, px))
}

/// Find the largest embedded baseline/progressive JPEG in a RAW file.
/// Works across vendors (CR2/CR3/NEF/ARW/RAF/ORF/DNG/...) because every one of
/// them embeds at least one full-ish JPEG preview.
pub fn largest_embedded_jpeg(data: &[u8]) -> Option<(usize, u32, u32)> {
    let mut best: Option<(usize, u32, u32)> = None;
    let mut i = 0;
    while i + 4 < data.len() {
        // SOI followed by any marker.
        if data[i] == 0xFF && data[i + 1] == 0xD8 && data[i + 2] == 0xFF {
            let m = data[i + 3];
            if matches!(m, 0xDB | 0xE0 | 0xE1 | 0xC4 | 0xC0 | 0xC2 | 0xDD | 0xFE | 0xEE) {
                let mut dec = jpeg_decoder::Decoder::new(&data[i..]);
                if dec.read_info().is_ok() {
                    if let Some(info) = dec.info() {
                        let lossy = matches!(
                            info.coding_process,
                            jpeg_decoder::CodingProcess::DctSequential | jpeg_decoder::CodingProcess::DctProgressive
                        );
                        let area = info.width as u64 * info.height as u64;
                        if lossy && info.width >= 160 && best.map_or(true, |b| area > b.1 as u64 * b.2 as u64) {
                            best = Some((i, info.width as u32, info.height as u32));
                        }
                    }
                }
            }
        }
        i += 1;
    }
    best
}

fn raw_fit(path: &Path, data: &[u8], max: usize) -> Result<Decoded> {
    if let Some((off, _, _)) = largest_embedded_jpeg(data) {
        if let Ok(d) = jpeg_fit(&data[off..], max) {
            return Ok(d);
        }
    }
    // Fall back to rawler (develops the raw if there is no usable preview: slow).
    let params = rawler::decoders::RawDecodeParams::default();
    let img = rawler::analyze::extract_preview_pixels(path, &params)
        .map_err(|e| anyhow!("rawler: {e}"))?
        .to_rgb8();
    let (sw, sh) = (img.width(), img.height());
    let rgb = Rgb8::new(sw as usize, sh as usize, img.into_raw()).resize_fit(max);
    Ok(Decoded { image: rgb, source_w: sw, source_h: sh })
}

fn generic_fit(data: &[u8], max: usize) -> Result<Decoded> {
    let img = image::load_from_memory(data).context("decoding image")?;
    let (sw, sh) = (img.width(), img.height());
    // Let `image` do a quick pre-shrink for huge PNG/TIFFs.
    let img = if sw as usize > max * 2 || sh as usize > max * 2 {
        img.thumbnail(max as u32 * 2, max as u32 * 2)
    } else {
        img
    };
    let rgb = img.to_rgb8();
    let (w, h) = (rgb.width() as usize, rgb.height() as usize);
    Ok(Decoded { image: Rgb8::new(w, h, rgb.into_raw()).resize_fit(max), source_w: sw, source_h: sh })
}

/// Encode RGB as a baseline JPEG for the thumbnail cache.
pub fn encode_jpeg(img: &Rgb8, quality: u8) -> Result<Vec<u8>> {
    let mut out = Vec::with_capacity(img.w * img.h / 4);
    let enc = jpeg_encoder::Encoder::new(&mut out, quality);
    enc.encode(&img.data, img.w as u16, img.h as u16, jpeg_encoder::ColorType::Rgb)
        .map_err(|e| anyhow!("jpeg encode: {e}"))?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gradient(w: usize, h: usize) -> Rgb8 {
        let mut d = Vec::with_capacity(w * h * 3);
        for y in 0..h {
            for x in 0..w {
                d.extend_from_slice(&[(x * 255 / w) as u8, (y * 255 / h) as u8, 128]);
            }
        }
        Rgb8::new(w, h, d)
    }

    #[test]
    fn jpeg_roundtrip_scaled() {
        let src = gradient(1600, 1200);
        let jpg = encode_jpeg(&src, 85).unwrap();
        let d = jpeg_fit(&jpg, 384).unwrap();
        assert_eq!((d.source_w, d.source_h), (1600, 1200));
        assert_eq!((d.image.w, d.image.h), (384, 288));
        // Colour roughly preserved at the right edge.
        let i = (144 * 384 + 380) * 3;
        assert!(d.image.data[i] > 230, "{}", d.image.data[i]);
    }

    #[test]
    fn finds_jpeg_inside_fake_raw() {
        let small = encode_jpeg(&gradient(200, 100), 80).unwrap();
        let big = encode_jpeg(&gradient(800, 600), 80).unwrap();
        let mut raw = vec![0u8; 5000];
        raw.extend_from_slice(&small);
        raw.extend_from_slice(&[0u8; 333]);
        let off = raw.len();
        raw.extend_from_slice(&big);
        raw.extend_from_slice(&[0u8; 100]);
        let (o, w, h) = largest_embedded_jpeg(&raw).unwrap();
        assert_eq!((o, w, h), (off, 800, 600));
        let d = raw_fit(Path::new("x.cr3"), &raw, 384).unwrap();
        assert_eq!(d.image.w, 384);
    }
}
