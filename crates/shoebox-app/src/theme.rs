//! Design tokens and small reusable building blocks.
//!
//! Direction: dark, soft and "bubbly" like Restate Cloud: generous radii,
//! pill-shaped controls and layered near-black surfaces, with information-dense
//! content inside. One violet-indigo accent. See docs/DESIGN.md.

use gpui::{prelude::*, *};

pub mod c {
    use gpui::{rgb, rgba, Rgba};
    pub fn bg() -> Rgba { rgb(0x0a0b0f) }
    pub fn panel() -> Rgba { rgb(0x111218) }
    pub fn raised() -> Rgba { rgb(0x181a22) }
    pub fn raised2() -> Rgba { rgb(0x20222d) }
    pub fn hover() -> Rgba { rgb(0x272a37) }
    pub fn border() -> Rgba { rgba(0xffffff14) }
    pub fn border_strong() -> Rgba { rgba(0xffffff26) }
    pub fn text() -> Rgba { rgb(0xeceef5) }
    pub fn text2() -> Rgba { rgb(0xa4a8ba) }
    pub fn muted() -> Rgba { rgb(0x6c7085) }
    pub fn accent() -> Rgba { rgb(0x7c6cff) }
    pub fn accent2() -> Rgba { rgb(0x4f8cff) }
    pub fn accent_soft() -> Rgba { rgba(0x7c6cff2e) }
    pub fn green() -> Rgba { rgb(0x4ade80) }
    pub fn red() -> Rgba { rgb(0xff5c6c) }
    pub fn yellow() -> Rgba { rgb(0xffc94d) }
    pub fn star() -> Rgba { rgb(0xffd166) }
    pub fn scrim() -> Rgba { rgba(0x05060acc) }
}

pub const R_SM: f32 = 8.;
pub const R_MD: f32 = 12.;
pub const R_LG: f32 = 18.;
pub const R_XL: f32 = 24.;
pub const PILL: f32 = 999.;

pub const SIDEBAR_W: f32 = 248.;
pub const INSPECTOR_W: f32 = 300.;
pub const TOPBAR_H: f32 = 60.;
pub const STATUS_H: f32 = 36.;

pub fn hex(s: &str) -> Rgba {
    let v = u32::from_str_radix(s.trim_start_matches('#'), 16).unwrap_or(0x888888);
    rgb(v)
}

pub fn accent_gradient() -> Background {
    linear_gradient(
        135.,
        linear_color_stop(c::accent(), 0.),
        linear_color_stop(c::accent2(), 1.),
    )
}

pub fn soft_shadow() -> Vec<BoxShadow> {
    vec![BoxShadow {
        color: hsla(0., 0., 0., 0.45),
        offset: point(px(0.), px(12.)),
        blur_radius: px(32.),
        spread_radius: px(0.),
        inset: false,
    }]
}

/// A rounded card surface.
pub fn card() -> Div {
    div().bg(c::raised()).border_1().border_color(c::border()).rounded(px(R_LG))
}

/// Pill-shaped button. `primary` uses the accent gradient.
pub fn pill(id: impl Into<ElementId>, label: impl Into<SharedString>, primary: bool) -> Stateful<Div> {
    let base = div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .gap_1p5()
        .h(px(30.))
        .px_3p5()
        .rounded(px(PILL))
        .text_size(px(12.5))
        .font_weight(FontWeight::MEDIUM)
        .cursor_pointer()
        .whitespace_nowrap()
        .child(label.into());
    if primary {
        base.bg(accent_gradient()).text_color(rgb(0xffffff)).hover(|s| s.opacity(0.9))
    } else {
        base.bg(c::raised2())
            .border_1()
            .border_color(c::border())
            .text_color(c::text())
            .hover(|s| s.bg(c::hover()))
    }
}

/// Small rounded chip for filters / tags.
pub fn chip(id: impl Into<ElementId>, label: impl Into<SharedString>, active: bool) -> Stateful<Div> {
    let d = div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .gap_1()
        .h(px(26.))
        .px_2p5()
        .rounded(px(PILL))
        .text_size(px(12.))
        .cursor_pointer()
        .whitespace_nowrap()
        .child(label.into());
    if active {
        d.bg(c::accent_soft()).border_1().border_color(c::accent()).text_color(c::text())
    } else {
        d.bg(c::raised()).border_1().border_color(c::border()).text_color(c::text2()).hover(|s| s.bg(c::hover()))
    }
}

/// Tiny uppercase section label.
pub fn label(text: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(10.5))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(c::muted())
        .child(text.into().to_uppercase())
}

/// Monospace-ish numeric stat badge, e.g. "ISO 800".
pub fn stat(k: impl Into<SharedString>, v: impl Into<SharedString>) -> Div {
    div()
        .flex()
        .flex_col()
        .gap_0p5()
        .px_2p5()
        .py_1p5()
        .rounded(px(R_MD))
        .bg(c::raised2())
        .child(div().text_size(px(10.)).text_color(c::muted()).child(k.into()))
        .child(div().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).text_color(c::text()).child(v.into()))
}

pub fn dot(color: impl Into<Hsla>, size: f32) -> Div {
    div().flex_none().size(px(size)).rounded(px(PILL)).bg(color.into())
}

pub fn fmt_shutter(s: f64) -> String {
    if s >= 1.0 {
        format!("{s:.1}s").replace(".0s", "s")
    } else {
        format!("1/{:.0}", 1.0 / s)
    }
}

pub fn fmt_bytes(b: u64) -> String {
    let b = b as f64;
    if b > 1e9 {
        format!("{:.1} GB", b / 1e9)
    } else if b > 1e6 {
        format!("{:.1} MB", b / 1e6)
    } else {
        format!("{:.0} KB", b / 1e3)
    }
}

/// Format camera wall-time millis (stored as if UTC) as "12 Jun 2024 · 14:03".
pub fn fmt_time(ms: i64) -> String {
    let (y, m, d, hh, mm) = civil(ms);
    format!("{d} {} {y} · {hh:02}:{mm:02}", MONTHS[(m - 1) as usize])
}

pub fn fmt_date(ms: i64) -> String {
    let (y, m, d, _, _) = civil(ms);
    format!("{d} {} {y}", MONTHS[(m - 1) as usize])
}

const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

fn civil(ms: i64) -> (i64, i64, i64, i64, i64) {
    let secs = ms.div_euclid(1000);
    let days = secs.div_euclid(86400);
    let rem = secs.rem_euclid(86400);
    // civil_from_days (Howard Hinnant)
    let z = days + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m, d, rem / 3600, (rem % 3600) / 60)
}

#[cfg(test)]
mod tests {
    #[test]
    fn time_format() {
        assert_eq!(super::fmt_time(1_709_208_001_250), "29 Feb 2024 · 12:00");
        assert_eq!(super::fmt_shutter(1.0 / 250.0), "1/250");
        assert_eq!(super::fmt_shutter(2.0), "2s");
    }
}
