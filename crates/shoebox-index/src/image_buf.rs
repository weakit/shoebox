//! A minimal RGB8 image buffer with the few operations the pipeline needs.
//! Resizing is an area-average (box) filter: decoders already shrink by
//! powers of two via DCT scaling, so the remaining factor is small and a
//! separable box filter is both fast and good-looking for downscales.

#[derive(Clone, Debug)]
pub struct Rgb8 {
    pub w: usize,
    pub h: usize,
    pub data: Vec<u8>,
}

impl Rgb8 {
    pub fn new(w: usize, h: usize, data: Vec<u8>) -> Self {
        debug_assert_eq!(data.len(), w * h * 3);
        Self { w, h, data }
    }

    /// Fit inside `max` x `max`, keeping the aspect ratio. Never upscales.
    pub fn resize_fit(&self, max: usize) -> Rgb8 {
        let (w, h) = fit(self.w, self.h, max);
        if w == self.w && h == self.h {
            return self.clone();
        }
        self.resize_exact(w, h)
    }

    pub fn resize_exact(&self, nw: usize, nh: usize) -> Rgb8 {
        let nw = nw.max(1);
        let nh = nh.max(1);
        let tmp = resample_h(&self.data, self.w, self.h, nw);
        let out = resample_v(&tmp, nw, self.h, nh);
        Rgb8 { w: nw, h: nh, data: out }
    }

    /// Rec. 601 luma.
    pub fn grey(&self) -> Vec<u8> {
        self.data
            .chunks_exact(3)
            .map(|p| ((p[0] as u32 * 299 + p[1] as u32 * 587 + p[2] as u32 * 114) / 1000) as u8)
            .collect()
    }

    /// Apply an EXIF orientation (1..=8) so the image is upright.
    pub fn orient(self, orientation: u8) -> Rgb8 {
        match orientation {
            2 => self.transform(false, true, false),
            3 => self.transform(false, true, true),
            4 => self.transform(false, false, true),
            5 => self.transform(true, false, false),
            6 => self.transform(true, true, false),
            7 => self.transform(true, true, true),
            8 => self.transform(true, false, true),
            _ => self,
        }
    }

    /// Generic transpose / flip. Output pixel (x, y) reads from source (sx, sy).
    fn transform(self, transpose: bool, flip_x: bool, flip_y: bool) -> Rgb8 {
        let (ow, oh) = if transpose { (self.h, self.w) } else { (self.w, self.h) };
        let mut out = vec![0u8; ow * oh * 3];
        for y in 0..oh {
            for x in 0..ow {
                let (mut sx, mut sy) = if transpose { (y, x) } else { (x, y) };
                // Flips are expressed in output space, then mapped back.
                if transpose {
                    if flip_x {
                        sy = self.h - 1 - sy;
                    }
                    if flip_y {
                        sx = self.w - 1 - sx;
                    }
                } else {
                    if flip_x {
                        sx = self.w - 1 - sx;
                    }
                    if flip_y {
                        sy = self.h - 1 - sy;
                    }
                }
                let si = (sy * self.w + sx) * 3;
                let di = (y * ow + x) * 3;
                out[di..di + 3].copy_from_slice(&self.data[si..si + 3]);
            }
        }
        Rgb8 { w: ow, h: oh, data: out }
    }

    /// BGRA with opaque alpha, the layout GPUI textures expect.
    pub fn to_bgra(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.w * self.h * 4);
        for p in self.data.chunks_exact(3) {
            out.extend_from_slice(&[p[2], p[1], p[0], 255]);
        }
        out
    }

    /// Per-channel + luma histograms, 256 bins each.
    pub fn histogram(&self) -> [[u32; 256]; 4] {
        let mut h = [[0u32; 256]; 4];
        for p in self.data.chunks_exact(3) {
            h[0][p[0] as usize] += 1;
            h[1][p[1] as usize] += 1;
            h[2][p[2] as usize] += 1;
            let l = (p[0] as u32 * 299 + p[1] as u32 * 587 + p[2] as u32 * 114) / 1000;
            h[3][l as usize] += 1;
        }
        h
    }
}

pub fn fit(w: usize, h: usize, max: usize) -> (usize, usize) {
    if w <= max && h <= max {
        return (w, h);
    }
    if w >= h {
        (max, ((h * max + w / 2) / w).max(1))
    } else {
        (((w * max + h / 2) / h).max(1), max)
    }
}

/// Fixed-point weights for resampling `src` samples to `dst` (box when shrinking,
/// linear when enlarging).
fn weights(src: usize, dst: usize) -> Vec<(usize, Vec<u32>)> {
    let mut out = Vec::with_capacity(dst);
    if dst >= src {
        // Linear interpolation (rare: only for tiny images).
        for i in 0..dst {
            let pos = ((i as f64 + 0.5) * src as f64 / dst as f64 - 0.5).max(0.0);
            let i0 = (pos.floor() as usize).min(src - 1);
            let i1 = (i0 + 1).min(src - 1);
            let f = pos - i0 as f64;
            let w1 = (f * 65536.0) as u32;
            if i1 == i0 {
                out.push((i0, vec![65536]));
            } else {
                out.push((i0, vec![65536 - w1, w1]));
            }
        }
        return out;
    }
    let scale = src as f64 / dst as f64;
    for i in 0..dst {
        let start = i as f64 * scale;
        let end = start + scale;
        let first = start.floor() as usize;
        let last = (end.ceil() as usize).min(src);
        let mut ws: Vec<f64> = (first..last)
            .map(|s| {
                let lo = (s as f64).max(start);
                let hi = ((s + 1) as f64).min(end);
                (hi - lo).max(0.0)
            })
            .collect();
        let total: f64 = ws.iter().sum();
        for w in ws.iter_mut() {
            *w /= total;
        }
        let mut fixed: Vec<u32> = ws.iter().map(|w| (w * 65536.0).round() as u32).collect();
        // Make weights sum to exactly 1.0 in fixed point.
        let sum: i64 = fixed.iter().map(|&w| w as i64).sum();
        if let Some(m) = fixed.iter_mut().max() {
            *m = (*m as i64 + 65536 - sum) as u32;
        }
        out.push((first, fixed));
    }
    out
}

fn resample_h(src: &[u8], w: usize, h: usize, nw: usize) -> Vec<u8> {
    let ws = weights(w, nw);
    let mut out = vec![0u8; nw * h * 3];
    for y in 0..h {
        let row = &src[y * w * 3..(y + 1) * w * 3];
        let orow = &mut out[y * nw * 3..(y + 1) * nw * 3];
        for (x, (first, wts)) in ws.iter().enumerate() {
            let mut acc = [32768u32; 3];
            for (k, &wt) in wts.iter().enumerate() {
                let i = (first + k) * 3;
                acc[0] += row[i] as u32 * wt;
                acc[1] += row[i + 1] as u32 * wt;
                acc[2] += row[i + 2] as u32 * wt;
            }
            orow[x * 3] = (acc[0] >> 16).min(255) as u8;
            orow[x * 3 + 1] = (acc[1] >> 16).min(255) as u8;
            orow[x * 3 + 2] = (acc[2] >> 16).min(255) as u8;
        }
    }
    out
}

fn resample_v(src: &[u8], w: usize, h: usize, nh: usize) -> Vec<u8> {
    let ws = weights(h, nh);
    let stride = w * 3;
    let mut out = vec![0u8; stride * nh];
    let mut acc = vec![0u32; stride];
    for (y, (first, wts)) in ws.iter().enumerate() {
        acc.iter_mut().for_each(|a| *a = 32768);
        for (k, &wt) in wts.iter().enumerate() {
            let row = &src[(first + k) * stride..(first + k + 1) * stride];
            for (a, &v) in acc.iter_mut().zip(row) {
                *a += v as u32 * wt;
            }
        }
        for (o, a) in out[y * stride..(y + 1) * stride].iter_mut().zip(&acc) {
            *o = (*a >> 16).min(255) as u8;
        }
    }
    let _ = h;
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fit_keeps_aspect() {
        assert_eq!(fit(6000, 4000, 384), (384, 256));
        assert_eq!(fit(4000, 6000, 384), (256, 384));
        assert_eq!(fit(100, 50, 384), (100, 50));
    }

    #[test]
    fn downscale_preserves_mean() {
        let data: Vec<u8> = (0..300 * 200 * 3).map(|i| (i % 256) as u8).collect();
        let img = Rgb8::new(300, 200, data);
        let small = img.resize_exact(37, 23);
        let mean = |d: &[u8]| d.iter().map(|&v| v as f64).sum::<f64>() / d.len() as f64;
        assert!((mean(&img.data) - mean(&small.data)).abs() < 3.0);
    }

    #[test]
    fn orientation_6_rotates_cw() {
        // 2x1 image: red, green. Rotated 90° CW -> 1x2: red on top.
        let img = Rgb8::new(2, 1, vec![255, 0, 0, 0, 255, 0]);
        let r = img.orient(6);
        assert_eq!((r.w, r.h), (1, 2));
        assert_eq!(&r.data[0..3], &[255, 0, 0]);
        let img = Rgb8::new(2, 1, vec![255, 0, 0, 0, 255, 0]);
        let r = img.orient(8);
        assert_eq!(&r.data[0..3], &[0, 255, 0]);
        let img = Rgb8::new(2, 1, vec![255, 0, 0, 0, 255, 0]);
        let r = img.orient(3);
        assert_eq!(&r.data[0..3], &[0, 255, 0]);
    }
}
