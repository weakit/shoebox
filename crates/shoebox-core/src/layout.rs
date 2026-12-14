//! Masonry layout for the photo grid, in both directions.
//!
//! - [`Masonry::Rows`]: justified rows (horizontal masonry). Every photo in a
//!   row has the same height; widths follow each photo's aspect ratio, and each
//!   row is scaled to fill the width exactly. The last row is not stretched.
//! - [`Masonry::Columns`]: vertical masonry. Fixed-width columns; each photo
//!   goes into the shortest column at its natural height.
//!
//! Both keep each photo's real shape, so portraits and landscapes sit side by
//! side without cropping. Pure geometry, no UI types: the app positions tiles
//! absolutely and draws only the ones on screen.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Masonry {
    #[default]
    Rows,
    Columns,
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }
    pub fn right(&self) -> f32 {
        self.x + self.w
    }
    pub fn cx(&self) -> f32 {
        self.x + self.w / 2.
    }
    pub fn cy(&self) -> f32 {
        self.y + self.h / 2.
    }
}

/// Clamp extreme panoramas and slivers so one photo can't dominate a row.
pub fn clamp_aspect(a: f32) -> f32 {
    if a.is_finite() && a > 0. {
        a.clamp(0.4, 3.0)
    } else {
        1.5
    }
}

/// Aspect ratio (w/h) from stored, already-oriented dimensions; 3:2 if unknown.
pub fn aspect_of(width: Option<u32>, height: Option<u32>) -> f32 {
    match (width, height) {
        (Some(w), Some(h)) if w > 0 && h > 0 => clamp_aspect(w as f32 / h as f32),
        _ => 1.5,
    }
}

/// Lay out photos with the given aspect ratios inside `width`. `size` is the
/// target row height (rows) or column width (columns). Returns one rect per
/// photo and the total height.
pub fn layout(mode: Masonry, aspects: &[f32], width: f32, size: f32, gap: f32) -> (Vec<Rect>, f32) {
    let width = width.max(1.);
    let size = size.max(16.);
    match mode {
        Masonry::Rows => rows(aspects, width, size, gap),
        Masonry::Columns => columns(aspects, width, size, gap),
    }
}

fn rows(aspects: &[f32], width: f32, target_h: f32, gap: f32) -> (Vec<Rect>, f32) {
    let mut out = Vec::with_capacity(aspects.len());
    let mut y = 0.;
    let mut start = 0;
    while start < aspects.len() {
        // Grow the row until it is at least as wide as the space at target height.
        let mut end = start;
        let mut sum = 0.;
        while end < aspects.len() {
            sum += clamp_aspect(aspects[end]);
            end += 1;
            let gaps = gap * (end - start - 1) as f32;
            if sum * target_h + gaps >= width {
                break;
            }
        }
        let n = end - start;
        let gaps = gap * (n - 1) as f32;
        let full = sum * target_h + gaps >= width;
        // Scale the row to fill the width, unless it is the short last row.
        let h = if full { (width - gaps) / sum } else { target_h };
        let mut x = 0.;
        for i in start..end {
            let w = clamp_aspect(aspects[i]) * h;
            out.push(Rect { x, y, w, h });
            x += w + gap;
        }
        if full {
            // Absorb rounding so the row ends exactly at the edge.
            if let Some(last) = out.last_mut() {
                last.w = (width - last.x).max(1.);
            }
        }
        y += h + gap;
        start = end;
    }
    (out, (y - gap).max(0.))
}

fn columns(aspects: &[f32], width: f32, target_w: f32, gap: f32) -> (Vec<Rect>, f32) {
    let n = (((width + gap) / (target_w + gap)).round() as usize).max(1);
    let col_w = (width - gap * (n - 1) as f32) / n as f32;
    let mut heights = vec![0f32; n];
    let mut out = Vec::with_capacity(aspects.len());
    for &a in aspects {
        let (c, _) = heights
            .iter()
            .enumerate()
            .min_by(|x, y| x.1.partial_cmp(y.1).unwrap())
            .unwrap();
        let h = col_w / clamp_aspect(a);
        out.push(Rect { x: c as f32 * (col_w + gap), y: heights[c], w: col_w, h });
        heights[c] += h + gap;
    }
    let total = heights.iter().cloned().fold(0., f32::max);
    (out, (total - gap).max(0.))
}

/// Indices of laid-out rects intersecting `[top, bottom]`. Layout emits rects
/// in nondecreasing y order; `max_height` bounds how far back to look.
pub fn visible(rects: &[Rect], max_height: f32, top: f32, bottom: f32) -> Vec<usize> {
    let start = rects.partition_point(|r| r.y < top - max_height);
    rects[start..]
        .iter()
        .enumerate()
        .take_while(|(_, r)| r.y <= bottom)
        .filter(|(_, r)| r.bottom() >= top)
        .map(|(i, _)| start + i)
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dir {
    Up,
    Down,
}

/// Keyboard navigation: the photo above or below `from`, picking the one whose
/// horizontal centre is closest among the nearest row (or column neighbour).
pub fn neighbor(rects: &[Rect], from: usize, dir: Dir) -> Option<usize> {
    let r = rects.get(from)?;
    let eps = 0.5;
    let candidates = rects.iter().enumerate().filter(|(i, o)| {
        *i != from
            && match dir {
                Dir::Down => o.y >= r.bottom() - eps,
                Dir::Up => o.bottom() <= r.y + eps,
            }
    });
    // Prefer photos that overlap horizontally (same column / under it in the
    // next row), then the nearest one vertically, then the closest centre.
    let key = |o: &Rect| {
        let dy = match dir {
            Dir::Down => o.y - r.bottom(),
            Dir::Up => r.y - o.bottom(),
        };
        let overlap = o.x < r.right() - eps && o.right() > r.x + eps;
        (!overlap, dy.max(0.), (o.cx() - r.cx()).abs())
    };
    candidates
        .min_by(|(_, a), (_, b)| {
            let (ka, kb) = (key(a), key(b));
            ka.0.cmp(&kb.0).then(ka.1.total_cmp(&kb.1)).then(ka.2.total_cmp(&kb.2))
        })
        .map(|(i, _)| i)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx(a: f32, b: f32) -> bool {
        (a - b).abs() < 0.01
    }

    #[test]
    fn rows_fill_the_width_and_keep_aspect() {
        let aspects = [1.5, 0.75, 1.0, 1.5, 0.75, 1.5, 1.5];
        let (r, total) = layout(Masonry::Rows, &aspects, 1000., 200., 8.);
        assert_eq!(r.len(), aspects.len());
        // Group by row (same y).
        let mut ys: Vec<f32> = r.iter().map(|x| x.y).collect();
        ys.dedup();
        for y in &ys[..ys.len() - 1] {
            let row: Vec<&Rect> = r.iter().filter(|x| x.y == *y).collect();
            assert!(approx(row.last().unwrap().right(), 1000.), "row at {y} ends at {}", row.last().unwrap().right());
            for (x, a) in row.iter().zip(&aspects) {
                let _ = a;
                assert!(x.h > 100. && x.h < 400.);
            }
        }
        // Aspect preserved (except the edge-absorbing last tile of a row).
        assert!(approx(r[0].w / r[0].h, 1.5));
        assert!(approx(r[1].w / r[1].h, 0.75));
        assert!(approx(total, r.last().unwrap().bottom()));
    }

    #[test]
    fn last_row_is_not_stretched() {
        let (r, _) = layout(Masonry::Rows, &[1.0], 1000., 200., 8.);
        assert_eq!(r[0], Rect { x: 0., y: 0., w: 200., h: 200. });
    }

    #[test]
    fn columns_go_to_the_shortest() {
        // Two columns of 496 px: tall photo left, then two landscapes right.
        let (r, total) = layout(Masonry::Columns, &[0.5, 2.0, 2.0, 1.0], 1000., 480., 8.);
        assert!(approx(r[0].x, 0.) && approx(r[1].x, 504.) && approx(r[2].x, 504.));
        assert!(approx(r[2].y, r[1].bottom() + 8.));
        assert!(approx(r[0].h, 992.)); // 496 / 0.5
        // Fourth photo goes right (248 + 8 + 248 + 8 = 512 < 1000).
        assert!(approx(r[3].x, 504.));
        assert!(approx(total, 512. + 496.));
    }

    #[test]
    fn extreme_aspects_are_clamped() {
        assert_eq!(clamp_aspect(10.), 3.0);
        assert_eq!(clamp_aspect(0.1), 0.4);
        assert_eq!(clamp_aspect(f32::NAN), 1.5);
        assert_eq!(aspect_of(None, Some(3)), 1.5);
        assert!(approx(aspect_of(Some(4000), Some(6000)), 0.6667));
    }

    #[test]
    fn visibility_band() {
        let (r, _) = layout(Masonry::Rows, &[1.0; 30], 500., 100., 0.);
        // 5 per row, 100 px rows.
        let v = visible(&r, 100., 150., 260.);
        // Rows 1 (100–200) and 2 (200–300) intersect.
        assert_eq!(v.first(), Some(&5));
        assert_eq!(v.last(), Some(&14));
    }

    #[test]
    fn up_down_navigation() {
        let (r, _) = layout(Masonry::Rows, &[1.0; 12], 400., 100., 0.);
        // 4 per row.
        assert_eq!(neighbor(&r, 1, Dir::Down), Some(5));
        assert_eq!(neighbor(&r, 5, Dir::Up), Some(1));
        assert_eq!(neighbor(&r, 9, Dir::Down), None);
        assert_eq!(neighbor(&r, 0, Dir::Up), None);
        let (c, _) = layout(Masonry::Columns, &[1.0, 0.5, 1.0, 1.0], 200., 100., 0.);
        // Columns: 0 left, 1 right (tall), 2 left under 0, 3 left under 2.
        assert_eq!(neighbor(&c, 0, Dir::Down), Some(2));
        assert_eq!(neighbor(&c, 2, Dir::Down), Some(3));
        assert_eq!(neighbor(&c, 3, Dir::Up), Some(2));
    }
}
