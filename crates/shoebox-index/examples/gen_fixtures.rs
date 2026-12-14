//! Generate a folder of realistic-ish test photos with EXIF.
//!
//!     cargo run --release -p shoebox-index --example gen_fixtures -- <out_dir> [count] [width]
//!
//! Photos come in "shoots" (bursts separated by hours/days), from a few cameras
//! and lenses, with varied ISO/aperture/shutter and colour themes, so the grid,
//! filters, colour search and shoot suggestions have something to chew on.

use shoebox_index::{decode, Rgb8};
use std::path::PathBuf;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let out = PathBuf::from(args.get(1).expect("usage: gen_fixtures <out_dir> [count] [width]"));
    let count: usize = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(300);
    let width: usize = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(3000);
    let height = width * 2 / 3;
    let cameras = [("Canon", "EOS R6", "RF24-70mm F2.8 L IS USM"), ("FUJIFILM", "X-T4", "XF35mmF1.4 R"), ("SONY", "ILCE-7M3", "FE 85mm F1.8")];
    let mut rng = 0x2545F4914F6CDD1Du64;
    let mut rand = move || {
        rng ^= rng << 13;
        rng ^= rng >> 7;
        rng ^= rng << 17;
        rng
    };
    let mut t: i64 = 1_717_200_000; // 2024-06-01
    let mut shoot = 0;
    let mut dir = out.clone();
    let mut theme = 0usize;
    for i in 0..count {
        if i % 40 == 0 {
            shoot += 1;
            t += 86_400 * (1 + (rand() % 9) as i64) + 3600 * (rand() % 12) as i64;
            dir = out.join(format!("DCIM/{:03}SHOOT", 99 + shoot));
            std::fs::create_dir_all(&dir).unwrap();
            theme = (rand() % 6) as usize;
        }
        t += 2 + (rand() % 90) as i64;
        let cam = cameras[(shoot + (i % 7 == 0) as usize) % cameras.len()];
        let img = scene(width, height, theme, &mut rand);
        let iso = [100, 200, 400, 800, 1600, 3200, 6400][(rand() % 7) as usize];
        let f = [1.4, 1.8, 2.8, 4.0, 5.6, 8.0, 11.0][(rand() % 7) as usize];
        let shutter_den = [4000, 1000, 250, 125, 60, 30, 8][(rand() % 7) as usize];
        let focal = [24, 35, 50, 70, 85, 135][(rand() % 6) as usize];
        let exif = build_exif(cam.0, cam.1, cam.2, t, iso, f, shutter_den, focal);
        let mut jpg = Vec::new();
        let mut enc = jpeg_encoder::Encoder::new(&mut jpg, 88);
        enc.add_app_segment(1, exif).unwrap();
        enc.encode(&img.data, img.w as u16, img.h as u16, jpeg_encoder::ColorType::Rgb).unwrap();
        std::fs::write(dir.join(format!("IMG_{:04}.JPG", i + 1)), jpg).unwrap();
        if (i + 1) % 50 == 0 {
            eprintln!("{} / {count}", i + 1);
        }
    }
    let _ = decode::encode_jpeg; // keep the dependency obvious
}

fn scene(w: usize, h: usize, theme: usize, rand: &mut impl FnMut() -> u64) -> Rgb8 {
    let palettes: [[[f32; 3]; 2]; 6] = [
        [[255., 140., 60.], [40., 20., 80.]],   // sunset
        [[120., 200., 255.], [20., 80., 40.]],  // sky over field
        [[230., 230., 235.], [60., 60., 70.]],  // monochrome-ish studio
        [[255., 90., 120.], [30., 10., 40.]],   // neon pink
        [[60., 170., 160.], [10., 40., 60.]],   // teal sea
        [[250., 220., 120.], [120., 70., 20.]], // golden
    ];
    let [top, bottom] = palettes[theme];
    let mut d = vec![0u8; w * h * 3];
    let horizon = 0.45 + (rand() % 20) as f32 / 100.;
    let (cx, cy, r) = ((rand() % w as u64) as f32, (rand() % h as u64) as f32 * 0.7, (h as f32) * (0.08 + (rand() % 20) as f32 / 100.));
    for y in 0..h {
        let fy = y as f32 / h as f32;
        let k = ((fy - horizon) * 4.).clamp(-1., 1.) * 0.5 + 0.5;
        for x in 0..w {
            let i = (y * w + x) * 3;
            let dx = x as f32 - cx;
            let dy = y as f32 - cy;
            let sun = (1. - ((dx * dx + dy * dy).sqrt() / r)).clamp(0., 1.);
            let noise = ((x.wrapping_mul(2654435761) ^ y.wrapping_mul(40503)) % 17) as f32 - 8.;
            for c in 0..3 {
                let base = top[c] * (1. - k) + bottom[c] * k;
                d[i + c] = (base + sun * 120. + noise).clamp(0., 255.) as u8;
            }
        }
    }
    Rgb8::new(w, h, d)
}

/// Minimal little-endian TIFF/EXIF blob ("Exif\0\0" + TIFF) with the tags Shoebox reads.
#[allow(clippy::too_many_arguments)]
fn build_exif(make: &str, model: &str, lens: &str, t: i64, iso: u16, f: f64, shutter_den: u32, focal: u32) -> Vec<u8> {
    let date = fmt_date(t);
    // Entries: (tag, type, count, value-bytes)
    let ascii = |s: &str| {
        let mut v = s.as_bytes().to_vec();
        v.push(0);
        v
    };
    let rational = |n: u32, d: u32| [n.to_le_bytes(), d.to_le_bytes()].concat();
    let ifd0: Vec<(u16, u16, Vec<u8>)> = vec![
        (0x010F, 2, ascii(make)),
        (0x0110, 2, ascii(model)),
        (0x0112, 3, 1u16.to_le_bytes().to_vec()),
    ];
    let exif_ifd: Vec<(u16, u16, Vec<u8>)> = vec![
        (0x829A, 5, rational(1, shutter_den)),
        (0x829D, 5, rational((f * 10.) as u32, 10)),
        (0x8827, 3, iso.to_le_bytes().to_vec()),
        (0x9003, 2, ascii(&date)),
        (0x920A, 5, rational(focal, 1)),
        (0xA434, 2, ascii(lens)),
    ];
    let mut tiff = b"II*\0".to_vec();
    tiff.extend_from_slice(&8u32.to_le_bytes());
    // Layout: IFD0 (with ExifIFD pointer) at 8, then its data, then Exif IFD, then its data.
    let ifd_size = |n: usize| 2 + n * 12 + 4;
    let ifd0_n = ifd0.len() + 1;
    let ifd0_data_start = 8 + ifd_size(ifd0_n);
    let ifd0_data_len: usize = ifd0.iter().map(|e| if e.2.len() > 4 { e.2.len() + (e.2.len() & 1) } else { 0 }).sum();
    let exif_start = ifd0_data_start + ifd0_data_len;
    let write_ifd = |tiff: &mut Vec<u8>, entries: &[(u16, u16, Vec<u8>)], data_start: usize, extra: Option<(u16, u32)>| {
        let mut data = Vec::new();
        let n = entries.len() + extra.is_some() as usize;
        tiff.extend_from_slice(&(n as u16).to_le_bytes());
        let mut all: Vec<(u16, u16, u32, Vec<u8>)> = entries
            .iter()
            .map(|(tag, ty, v)| {
                let count = match ty {
                    2 => v.len() as u32,
                    3 => (v.len() / 2) as u32,
                    5 => (v.len() / 8) as u32,
                    _ => 1,
                };
                (*tag, *ty, count, v.clone())
            })
            .collect();
        if let Some((tag, off)) = extra {
            all.push((tag, 4, 1, off.to_le_bytes().to_vec()));
        }
        all.sort_by_key(|e| e.0);
        for (tag, ty, count, v) in all {
            tiff.extend_from_slice(&tag.to_le_bytes());
            tiff.extend_from_slice(&ty.to_le_bytes());
            tiff.extend_from_slice(&count.to_le_bytes());
            if v.len() <= 4 {
                let mut b = v.clone();
                b.resize(4, 0);
                tiff.extend_from_slice(&b);
            } else {
                tiff.extend_from_slice(&((data_start + data.len()) as u32).to_le_bytes());
                data.extend_from_slice(&v);
                if v.len() & 1 == 1 {
                    data.push(0);
                }
            }
        }
        tiff.extend_from_slice(&0u32.to_le_bytes());
        tiff.extend_from_slice(&data);
    };
    write_ifd(&mut tiff, &ifd0, ifd0_data_start, Some((0x8769, exif_start as u32)));
    assert_eq!(tiff.len(), exif_start);
    let exif_data_start = exif_start + ifd_size(exif_ifd.len());
    write_ifd(&mut tiff, &exif_ifd, exif_data_start, None);
    let mut out = b"Exif\0\0".to_vec();
    out.extend_from_slice(&tiff);
    out
}

fn fmt_date(t: i64) -> String {
    let days = t.div_euclid(86400);
    let rem = t.rem_euclid(86400);
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + (m <= 2) as i64;
    format!("{y:04}:{m:02}:{d:02} {:02}:{:02}:{:02}", rem / 3600, (rem % 3600) / 60, rem % 60)
}
