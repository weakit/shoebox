//! Cheap visual analysis run on the grid thumbnail: thumbhash placeholder,
//! colour palette, dominant hue, perceptual hash and sharpness.

use crate::image_buf::Rgb8;
use shoebox_core::Analysis;

/// Everything here works on a small RGB image (the 384px grid thumb).
pub fn analyse(thumb: &Rgb8) -> Analysis {
    let small = thumb.resize_fit(100);
    let thumbhash = thumbhash_of(&small);
    let tiny = thumb.resize_fit(48);
    let palette = palette(&tiny, 5);
    let hue = dominant_hue(&tiny);
    Analysis {
        thumbhash,
        palette: palette.iter().map(|c| format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2])).collect(),
        hue,
        phash: dhash(thumb),
        sharpness: sharpness(thumb),
        width: None,
        height: None,
    }
}

pub fn thumbhash_of(img: &Rgb8) -> Vec<u8> {
    let mut rgba = Vec::with_capacity(img.w * img.h * 4);
    for px in img.data.chunks_exact(3) {
        rgba.extend_from_slice(&[px[0], px[1], px[2], 255]);
    }
    thumbhash::rgba_to_thumb_hash(img.w, img.h, &rgba)
}

/// Decode a thumbhash to (w, h, rgba).
pub fn thumbhash_to_rgba(hash: &[u8]) -> Option<(usize, usize, Vec<u8>)> {
    thumbhash::thumb_hash_to_rgba(hash).ok()
}

/// 64-bit difference hash: compare horizontally adjacent pixels on a 9x8 grey image.
/// Near-identical shots (bursts, re-exports) share the same or a close hash.
pub fn dhash(img: &Rgb8) -> u64 {
    let g = img.resize_exact(9, 8).grey();
    let mut h = 0u64;
    for y in 0..8 {
        for x in 0..8 {
            let l = g[y * 9 + x];
            let r = g[y * 9 + x + 1];
            h = (h << 1) | (l > r) as u64;
        }
    }
    h
}

/// Variance of the Laplacian over a grey version of the image. Higher = sharper.
/// Only meaningful relative to other photos at the same thumbnail size.
pub fn sharpness(img: &Rgb8) -> f64 {
    let g = img.grey();
    let (w, h) = (img.w, img.h);
    if w < 3 || h < 3 {
        return 0.0;
    }
    let mut sum = 0.0f64;
    let mut sum_sq = 0.0f64;
    let mut n = 0.0f64;
    for y in 1..h - 1 {
        for x in 1..w - 1 {
            let c = g[y * w + x] as f64;
            let lap = g[(y - 1) * w + x] as f64 + g[(y + 1) * w + x] as f64 + g[y * w + x - 1] as f64
                + g[y * w + x + 1] as f64
                - 4.0 * c;
            sum += lap;
            sum_sq += lap * lap;
            n += 1.0;
        }
    }
    let mean = sum / n;
    sum_sq / n - mean * mean
}

/// Dominant hue in degrees, weighted by saturation. `None` for near-greyscale images.
pub fn dominant_hue(img: &Rgb8) -> Option<f64> {
    let mut bins = [0.0f64; 36];
    let mut total_sat = 0.0;
    let mut count = 0.0;
    for px in img.data.chunks_exact(3) {
        let (h, s, v) = rgb_to_hsv(px[0], px[1], px[2]);
        count += 1.0;
        if s < 0.18 || v < 0.12 {
            continue;
        }
        let w = s * v;
        bins[((h / 10.0) as usize).min(35)] += w;
        total_sat += w;
    }
    if count == 0.0 || total_sat / count < 0.06 {
        return None;
    }
    // Smooth over neighbouring bins so a hue on a bin edge is not split.
    let (best, _) = (0..36)
        .map(|i| (i, bins[(i + 35) % 36] * 0.5 + bins[i] + bins[(i + 1) % 36] * 0.5))
        .fold((0, -1.0), |acc, (i, v)| if v > acc.1 { (i, v) } else { acc });
    Some(best as f64 * 10.0 + 5.0)
}

pub fn rgb_to_hsv(r: u8, g: u8, b: u8) -> (f64, f64, f64) {
    let (r, g, b) = (r as f64 / 255.0, g as f64 / 255.0, b as f64 / 255.0);
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let d = max - min;
    let h = if d == 0.0 {
        0.0
    } else if max == r {
        60.0 * (((g - b) / d).rem_euclid(6.0))
    } else if max == g {
        60.0 * ((b - r) / d + 2.0)
    } else {
        60.0 * ((r - g) / d + 4.0)
    };
    let s = if max == 0.0 { 0.0 } else { d / max };
    (h, s, max)
}

// ---- palette: k-means in CIE Lab --------------------------------------------

fn srgb_to_linear(c: u8) -> f64 {
    let c = c as f64 / 255.0;
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn linear_to_srgb(c: f64) -> u8 {
    let c = c.clamp(0.0, 1.0);
    let v = if c <= 0.0031308 { c * 12.92 } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 };
    (v * 255.0).round() as u8
}

fn to_lab(p: &[u8]) -> [f64; 3] {
    let (r, g, b) = (srgb_to_linear(p[0]), srgb_to_linear(p[1]), srgb_to_linear(p[2]));
    let x = (0.4124 * r + 0.3576 * g + 0.1805 * b) / 0.95047;
    let y = 0.2126 * r + 0.7152 * g + 0.0722 * b;
    let z = (0.0193 * r + 0.1192 * g + 0.9505 * b) / 1.08883;
    let f = |t: f64| if t > 0.008856 { t.cbrt() } else { 7.787 * t + 16.0 / 116.0 };
    let (fx, fy, fz) = (f(x), f(y), f(z));
    [116.0 * fy - 16.0, 500.0 * (fx - fy), 200.0 * (fy - fz)]
}

fn from_lab(l: &[f64; 3]) -> [u8; 3] {
    let fy = (l[0] + 16.0) / 116.0;
    let fx = fy + l[1] / 500.0;
    let fz = fy - l[2] / 200.0;
    let inv = |t: f64| if t.powi(3) > 0.008856 { t.powi(3) } else { (t - 16.0 / 116.0) / 7.787 };
    let (x, y, z) = (inv(fx) * 0.95047, inv(fy), inv(fz) * 1.08883);
    let r = 3.2406 * x - 1.5372 * y - 0.4986 * z;
    let g = -0.9689 * x + 1.8758 * y + 0.0415 * z;
    let b = 0.0557 * x - 0.2040 * y + 1.0570 * z;
    [linear_to_srgb(r), linear_to_srgb(g), linear_to_srgb(b)]
}

/// Up to `k` dominant colours, most common first. Deterministic (no RNG).
pub fn palette(img: &Rgb8, k: usize) -> Vec<[u8; 3]> {
    let pts: Vec<[f64; 3]> = img.data.chunks_exact(3).map(to_lab).collect();
    if pts.is_empty() {
        return vec![];
    }
    let k = k.min(pts.len());
    // Seed with k-means++-style farthest points, starting from the mean.
    let mean = pts.iter().fold([0.0; 3], |a, p| [a[0] + p[0], a[1] + p[1], a[2] + p[2]]);
    let n = pts.len() as f64;
    let mut centers = vec![[mean[0] / n, mean[1] / n, mean[2] / n]];
    let d2 = |a: &[f64; 3], b: &[f64; 3]| (a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2);
    while centers.len() < k {
        let far = pts
            .iter()
            .max_by(|a, b| {
                let da = centers.iter().map(|c| d2(a, c)).fold(f64::MAX, f64::min);
                let db = centers.iter().map(|c| d2(b, c)).fold(f64::MAX, f64::min);
                da.partial_cmp(&db).unwrap()
            })
            .unwrap();
        centers.push(*far);
    }
    let mut assign = vec![0usize; pts.len()];
    for _ in 0..8 {
        for (i, p) in pts.iter().enumerate() {
            assign[i] = (0..k).min_by(|&a, &b| d2(p, &centers[a]).partial_cmp(&d2(p, &centers[b])).unwrap()).unwrap();
        }
        let mut sums = vec![[0.0f64; 4]; k];
        for (i, p) in pts.iter().enumerate() {
            let s = &mut sums[assign[i]];
            s[0] += p[0];
            s[1] += p[1];
            s[2] += p[2];
            s[3] += 1.0;
        }
        for (c, s) in centers.iter_mut().zip(&sums) {
            if s[3] > 0.0 {
                *c = [s[0] / s[3], s[1] / s[3], s[2] / s[3]];
            }
        }
    }
    let mut counts = vec![0usize; k];
    for a in &assign {
        counts[*a] += 1;
    }
    let mut order: Vec<usize> = (0..k).filter(|&i| counts[i] > 0).collect();
    order.sort_by(|a, b| counts[*b].cmp(&counts[*a]));
    order.into_iter().map(|i| from_lab(&centers[i])).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid(w: usize, h: usize, c: [u8; 3]) -> Rgb8 {
        Rgb8 { w, h, data: c.iter().copied().cycle().take(w * h * 3).collect() }
    }

    #[test]
    fn thumbhash_roundtrip() {
        let img = solid(64, 48, [200, 40, 40]);
        let hash = thumbhash_of(&img);
        assert!(hash.len() < 40, "thumbhash should be tiny, was {}", hash.len());
        let (w, h, rgba) = thumbhash_to_rgba(&hash).unwrap();
        assert!(w > 0 && h > 0);
        assert!(w > h, "aspect ratio preserved");
        // Centre pixel stays reddish.
        let i = (h / 2 * w + w / 2) * 4;
        assert!(rgba[i] > 150 && rgba[i + 1] < 100, "{:?}", &rgba[i..i + 4]);
    }

    #[test]
    fn hue_and_palette() {
        let red = solid(32, 32, [230, 20, 20]);
        let h = dominant_hue(&red).unwrap();
        assert!(!(15.0..=345.0).contains(&h), "red hue near 0, got {h}");
        assert!(dominant_hue(&solid(32, 32, [128, 128, 128])).is_none());
        let p = palette(&red, 3);
        assert_eq!(p.len(), 1);
        assert!(p[0][0] > 200);
    }

    #[test]
    fn sharp_beats_flat() {
        let mut checker = solid(64, 64, [0, 0, 0]);
        for y in 0..64 {
            for x in 0..64 {
                if (x + y) % 2 == 0 {
                    let i = (y * 64 + x) * 3;
                    checker.data[i..i + 3].copy_from_slice(&[255, 255, 255]);
                }
            }
        }
        assert!(sharpness(&checker) > sharpness(&solid(64, 64, [90, 90, 90])) + 1000.0);
    }

    #[test]
    fn dhash_stable_under_resize() {
        let mut img = solid(128, 96, [0, 0, 0]);
        for y in 0..96 {
            for x in 0..128 {
                let i = (y * 128 + x) * 3;
                let v = (x * 2) as u8;
                img.data[i..i + 3].copy_from_slice(&[v, v / 2, 255 - v]);
            }
        }
        let a = dhash(&img);
        let b = dhash(&img.resize_fit(64));
        assert!((a ^ b).count_ones() <= 4);
    }
}
