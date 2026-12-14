//! Metadata stage: content hash + EXIF, reading as little of the file as possible
//! (the head and tail only), so a slow SD card is scanned in seconds.

use anyhow::{anyhow, Result};
use exif::{In, Tag, Value};
use shoebox_core::{AssetKind, ExtractedMeta};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

/// How much of the start of a file to read. EXIF lives here for JPEG and for
/// TIFF-based RAWs (NEF/ARW/CR2/DNG/ORF/PEF...).
const HEAD: usize = 512 * 1024;
const HASH_HEAD: usize = 64 * 1024;
const HASH_TAIL: u64 = 16 * 1024;

pub struct Head {
    pub bytes: Vec<u8>,
    pub tail: Vec<u8>,
    pub size: u64,
}

pub fn read_head(path: &Path) -> Result<Head> {
    let mut f = File::open(path)?;
    let size = f.metadata()?.len();
    let mut bytes = Vec::with_capacity(HEAD.min(size as usize));
    (&mut f).take(HEAD as u64).read_to_end(&mut bytes)?;
    let mut tail = Vec::new();
    if size > HEAD as u64 {
        f.seek(SeekFrom::Start(size.saturating_sub(HASH_TAIL)))?;
        f.read_to_end(&mut tail)?;
    }
    Ok(Head { bytes, tail, size })
}

/// Stable content identity: size + first 64 KB + last 16 KB. Cheap on slow media,
/// and collisions between real photos are practically impossible because the
/// head contains EXIF with sub-second timestamps and serial numbers.
pub fn content_hash(size: u64, head: &[u8], tail: &[u8]) -> String {
    let mut h = blake3::Hasher::new();
    h.update(&size.to_le_bytes());
    h.update(&head[..head.len().min(HASH_HEAD)]);
    if tail.is_empty() && head.len() as u64 == size && size > HASH_TAIL {
        h.update(&head[head.len() - HASH_TAIL as usize..]);
    } else {
        h.update(tail);
    }
    h.finalize().to_hex()[..32].to_string()
}

/// Hash from fully-read bytes (same result as head+tail reading).
pub fn content_hash_of(bytes: &[u8]) -> String {
    let size = bytes.len() as u64;
    let head = &bytes[..bytes.len().min(HEAD)];
    let tail = if size > HEAD as u64 { &bytes[(size - HASH_TAIL) as usize..] } else { &[][..] };
    content_hash(size, head, tail)
}

pub fn extract(path: &Path, rel_path: &str, kind: AssetKind, head: &Head) -> Result<ExtractedMeta> {
    let mut m = ExtractedMeta {
        content_hash: content_hash(head.size, &head.bytes, &head.tail),
        orientation: 1,
        ..Default::default()
    };
    match read_exif(&head.bytes) {
        Ok(exif) => fill_from_exif(&mut m, &exif),
        Err(_) if kind == AssetKind::Raw => {
            // CR3 and friends: ISO-BMFF containers kamadak-exif cannot parse.
            let _ = fill_from_rawler(&mut m, path);
        }
        Err(_) => {}
    }
    if m.width.is_none() && kind == AssetKind::Jpeg {
        if let Some((w, h)) = jpeg_dims(&head.bytes) {
            m.width = Some(w);
            m.height = Some(h);
        }
    }
    if matches!(m.orientation, 5..=8) {
        // Store display dimensions.
        if let (Some(w), Some(h)) = (m.width, m.height) {
            m.width = Some(h);
            m.height = Some(w);
        }
    }
    m.pair_key = pair_key(rel_path, m.taken_at);
    Ok(m)
}

/// RAW+JPEG pairing key: same folder, same file stem, same capture second.
pub fn pair_key(rel_path: &str, taken_at: Option<i64>) -> Option<String> {
    let taken = taken_at?;
    let p = rel_path.replace('\\', "/").to_lowercase();
    let stem = match p.rfind('.') {
        Some(i) if i > p.rfind('/').map_or(0, |s| s + 1) => &p[..i],
        _ => &p,
    };
    Some(format!("{stem}@{}", taken / 1000))
}

fn read_exif(head: &[u8]) -> Result<exif::Exif> {
    let reader = exif::Reader::new();
    let is_tiff = head.len() > 4 && (&head[..4] == b"II*\0" || &head[..4] == b"MM\0*" || &head[..4] == b"IIRO" || &head[..4] == b"IIU\0");
    if is_tiff {
        // Parse the TIFF structure from the head only; tags pointing past it are skipped.
        let mut r = exif::Reader::new();
        r.continue_on_error(true);
        return match r.read_raw(head.to_vec()) {
            Ok(e) => Ok(e),
            Err(e) => e.distill_partial_result(|_| {}).map_err(|e| anyhow!("{e}")),
        };
    }
    let mut cur = std::io::Cursor::new(head);
    reader.read_from_container(&mut cur).map_err(|e| anyhow!("{e}"))
}

fn field<'a>(exif: &'a exif::Exif, tag: Tag) -> Option<&'a exif::Field> {
    exif.get_field(tag, In::PRIMARY)
}

fn ascii(exif: &exif::Exif, tag: Tag) -> Option<String> {
    match &field(exif, tag)?.value {
        Value::Ascii(v) => {
            let s = v.iter().map(|b| String::from_utf8_lossy(b).trim().to_string()).collect::<Vec<_>>().join(" ");
            let s = s.trim_matches(char::from(0)).trim().to_string();
            (!s.is_empty()).then_some(s)
        }
        _ => None,
    }
}

fn rational(exif: &exif::Exif, tag: Tag) -> Option<f64> {
    match &field(exif, tag)?.value {
        Value::Rational(v) => v.first().map(|r| r.to_f64()).filter(|v| v.is_finite()),
        Value::SRational(v) => v.first().map(|r| r.to_f64()).filter(|v| v.is_finite()),
        other => other.get_uint(0).map(|v| v as f64),
    }
}

fn uint(exif: &exif::Exif, tag: Tag) -> Option<u32> {
    field(exif, tag)?.value.get_uint(0)
}

fn fill_from_exif(m: &mut ExtractedMeta, exif: &exif::Exif) {
    m.camera_make = ascii(exif, Tag::Make);
    m.camera_model = ascii(exif, Tag::Model);
    m.lens = ascii(exif, Tag::LensModel);
    m.iso = uint(exif, Tag::PhotographicSensitivity).filter(|&v| v > 0);
    m.aperture = rational(exif, Tag::FNumber).filter(|&v| v > 0.0);
    m.shutter = rational(exif, Tag::ExposureTime).filter(|&v| v > 0.0);
    m.focal_length = rational(exif, Tag::FocalLength).filter(|&v| v > 0.0);
    m.orientation = uint(exif, Tag::Orientation).map(|v| v as u8).filter(|v| (1..=8).contains(v)).unwrap_or(1);
    m.width = uint(exif, Tag::PixelXDimension).filter(|&v| v > 0);
    m.height = uint(exif, Tag::PixelYDimension).filter(|&v| v > 0);
    let sub = ascii(exif, Tag::SubSecTimeOriginal);
    m.taken_at = ascii(exif, Tag::DateTimeOriginal)
        .or_else(|| ascii(exif, Tag::DateTimeDigitized))
        .or_else(|| ascii(exif, Tag::DateTime))
        .and_then(|s| parse_exif_datetime(&s, sub.as_deref()));
    m.gps = gps(exif);
    // Keep the model readable: "Canon EOS R6" rather than "Canon Canon EOS R6".
    if let (Some(make), Some(model)) = (&m.camera_make, &m.camera_model) {
        let first = make.split_whitespace().next().unwrap_or("");
        if !first.is_empty() && !model.to_lowercase().starts_with(&first.to_lowercase()) {
            m.camera_model = Some(format!("{first} {model}"));
        }
    }
}

fn gps(exif: &exif::Exif) -> Option<(f64, f64)> {
    fn dms(f: &exif::Field) -> Option<f64> {
        match &f.value {
            Value::Rational(v) if v.len() >= 3 => Some(v[0].to_f64() + v[1].to_f64() / 60.0 + v[2].to_f64() / 3600.0),
            _ => None,
        }
    }
    let lat = dms(field(exif, Tag::GPSLatitude)?)?;
    let lon = dms(field(exif, Tag::GPSLongitude)?)?;
    let lat_s = ascii(exif, Tag::GPSLatitudeRef).unwrap_or_default();
    let lon_w = ascii(exif, Tag::GPSLongitudeRef).unwrap_or_default();
    let lat = if lat_s.starts_with('S') { -lat } else { lat };
    let lon = if lon_w.starts_with('W') { -lon } else { lon };
    (lat != 0.0 || lon != 0.0).then_some((lat, lon))
}

fn fill_from_rawler(m: &mut ExtractedMeta, path: &Path) -> Result<()> {
    let src = rawler::rawsource::RawSource::new(path)?;
    let dec = rawler::get_decoder(&src).map_err(|e| anyhow!("{e}"))?;
    let md = dec
        .raw_metadata(&src, &rawler::decoders::RawDecodeParams::default())
        .map_err(|e| anyhow!("{e}"))?;
    let e = &md.exif;
    let r = |r: &Option<rawler::formats::tiff::Rational>| r.as_ref().filter(|r| r.d != 0).map(|r| r.n as f64 / r.d as f64);
    m.camera_make = Some(md.make.clone()).filter(|s| !s.is_empty());
    m.camera_model = Some(format!("{} {}", md.make, md.model).trim().to_string()).filter(|s| !s.is_empty());
    m.lens = e.lens_model.clone();
    m.iso = e.iso_speed_ratings.map(u32::from).or(e.iso_speed);
    m.aperture = r(&e.fnumber);
    m.shutter = r(&e.exposure_time);
    m.focal_length = r(&e.focal_length);
    m.orientation = e.orientation.map(|o| o as u8).filter(|o| (1..=8).contains(o)).unwrap_or(1);
    m.taken_at = e
        .date_time_original
        .as_deref()
        .or(e.create_date.as_deref())
        .and_then(|s| parse_exif_datetime(s, e.sub_sec_time_original.as_deref()));
    Ok(())
}

/// "2024:06:01 14:03:22" (+ optional sub-second digits) -> unix millis.
/// Camera clocks have no zone, so the wall time is stored as if it were UTC and
/// displayed back the same way: what she sees matches the camera.
pub fn parse_exif_datetime(s: &str, subsec: Option<&str>) -> Option<i64> {
    let s = s.trim();
    let b = s.as_bytes();
    if b.len() < 19 {
        return None;
    }
    let num = |a: usize, l: usize| std::str::from_utf8(&b[a..a + l]).ok()?.parse::<i64>().ok();
    let (y, mo, d, h, mi, se) = (num(0, 4)?, num(5, 2)?, num(8, 2)?, num(11, 2)?, num(14, 2)?, num(17, 2)?);
    if y < 1900 || !(1..=12).contains(&mo) || !(1..=31).contains(&d) || h > 23 || mi > 59 || se > 60 {
        return None;
    }
    let days = days_from_civil(y, mo, d);
    let mut ms = ((days * 24 + h) * 60 + mi) * 60_000 + se * 1000;
    if let Some(sub) = subsec {
        let digits: String = sub.trim().chars().take_while(|c| c.is_ascii_digit()).take(3).collect();
        if !digits.is_empty() {
            let v: i64 = digits.parse().unwrap_or(0);
            ms += v * 10i64.pow(3 - digits.len() as u32);
        }
    }
    Some(ms)
}

/// Howard Hinnant's days-from-civil algorithm.
pub fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

/// Dimensions from a JPEG SOF marker without decoding.
pub fn jpeg_dims(data: &[u8]) -> Option<(u32, u32)> {
    let mut d = jpeg_decoder::Decoder::new(data);
    d.read_info().ok()?;
    let i = d.info()?;
    Some((i.width as u32, i.height as u32))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exif_dates() {
        assert_eq!(parse_exif_datetime("1970:01:01 00:00:00", None), Some(0));
        assert_eq!(parse_exif_datetime("2024:02:29 12:00:01", Some("25")), Some(1_709_208_001_250));
        assert_eq!(parse_exif_datetime("0000:00:00 00:00:00", None), None);
        assert_eq!(parse_exif_datetime("garbage", None), None);
    }

    #[test]
    fn pairing_keys() {
        let t = Some(1_700_000_000_123);
        assert_eq!(pair_key("DCIM/100CANON/IMG_0001.CR3", t), pair_key("DCIM/100CANON/IMG_0001.JPG", t));
        assert_ne!(pair_key("DCIM/100CANON/IMG_0001.CR3", t), pair_key("DCIM/101CANON/IMG_0001.JPG", t));
        assert_eq!(pair_key("a.jpg", None), None);
    }

    #[test]
    fn hash_head_tail_matches_full_read() {
        let data: Vec<u8> = (0..2_000_000u32).map(|i| (i * 7 % 251) as u8).collect();
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("x.bin");
        std::fs::write(&p, &data).unwrap();
        let h = read_head(&p).unwrap();
        assert_eq!(content_hash(h.size, &h.bytes, &h.tail), content_hash_of(&data));
        let small = &data[..1000];
        std::fs::write(&p, small).unwrap();
        let h = read_head(&p).unwrap();
        assert_eq!(content_hash(h.size, &h.bytes, &h.tail), content_hash_of(small));
    }
}
