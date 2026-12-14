//! Design tokens and small reusable building blocks.
//!
//! Direction: Restate Cloud's dark theme. The values are taken from Restate's
//! open-source web UI (`libs/util/styles/src/theme.css`, `[data-theme='dark']`),
//! converted from OKLCH to sRGB. Blue-tinted slate surfaces (hue 264), very faint
//! white hairlines, Tailwind blue as the accent, rounded-xl controls and nested
//! "section" cards. See docs/DESIGN.md.

use gpui::{prelude::*, *};

pub mod c {
    use gpui::{rgb, rgba, Rgba};
    // Surfaces, darkest to lightest (oklch L 0.20 … 0.44, C 0.022, H 264).
    /// Sidebar and full-screen photo stages.
    pub fn sunken() -> Rgba { rgb(0x111620) }
    /// Window background.
    pub fn canvas() -> Rgba { rgb(0x161c26) }
    /// Menus, dialogs and the outer shell of a section.
    pub fn overlay() -> Rgba { rgb(0x1c222c) }
    /// Toolbar, active nav item, badges.
    pub fn subtle() -> Rgba { rgb(0x222833) }
    /// Cards.
    pub fn surface() -> Rgba { rgb(0x292f3a) }
    pub fn muted_bg() -> Rgba { rgb(0x323844) }
    /// Secondary buttons.
    pub fn raised() -> Rgba { rgb(0x3b414d) }
    pub fn emphasis() -> Rgba { rgb(0x3e4450) }
    /// White washes for hover / pressed over any surface.
    pub fn tint_subtle() -> Rgba { rgba(0xffffff08) }
    pub fn tint() -> Rgba { rgba(0xffffff0f) }
    /// Inputs and wells: black 26 % over whatever is below.
    pub fn inset() -> Rgba { rgba(0x00000042) }
    pub fn backdrop() -> Rgba { rgba(0x00000099) }
    pub fn scrim() -> Rgba { rgba(0x0b0e14b8) }

    // Hairlines.
    pub fn border_muted() -> Rgba { rgba(0xffffff09) }
    pub fn border() -> Rgba { rgba(0xffffff0e) }
    pub fn border_strong() -> Rgba { rgba(0xffffff17) }
    pub fn border_tint() -> Rgba { rgba(0xffffff12) }
    pub fn overlay_edge() -> Rgba { rgba(0xffffff1f) }

    // Text (oklch L 0.955 … 0.5).
    pub fn text() -> Rgba { rgb(0xeef0f4) }
    pub fn text2() -> Rgba { rgb(0xd7d9dd) }
    pub fn text3() -> Rgba { rgb(0xbcbec1) }
    pub fn muted() -> Rgba { rgb(0xa0a1a5) }
    pub fn subtle_text() -> Rgba { rgb(0x838588) }
    pub fn faint() -> Rgba { rgb(0x626366) }

    // Accent: Tailwind blue.
    /// blue-600: primary buttons.
    pub fn accent() -> Rgba { rgb(0x155dfc) }
    /// blue-500: hover, selection rings, progress.
    pub fn accent_vivid() -> Rgba { rgb(0x2b7fff) }
    /// blue-400: accent text and icons.
    pub fn accent_text() -> Rgba { rgb(0x51a2ff) }
    /// blue-300: accent text on accent-tinted backgrounds.
    pub fn accent_strong() -> Rgba { rgb(0x8ec5ff) }
    /// blue-500 mixed 14 % / 22 % into surface.
    pub fn accent_subtle() -> Rgba { rgb(0x293a56) }
    pub fn accent_muted() -> Rgba { rgb(0x294165) }
    /// blue-500 mixed 26 % into transparent: accent hairline.
    pub fn accent_border() -> Rgba { rgba(0x2b7fff42) }

    // Status.
    pub fn green() -> Rgba { rgb(0x00c950) }
    pub fn green_text() -> Rgba { rgb(0x05df72) }
    pub fn green_subtle() -> Rgba { rgb(0x23453d) }
    pub fn red() -> Rgba { rgb(0xfb2c36) }
    pub fn red_text() -> Rgba { rgb(0xff6467) }
    pub fn red_subtle() -> Rgba { rgb(0x462f39) }
    pub fn warning() -> Rgba { rgb(0xff9f23) }
    pub fn star() -> Rgba { rgb(0xffb900) }
}

pub const R_SM: f32 = 6.; // rounded-md
pub const R_MD: f32 = 8.; // rounded-lg
pub const R_LG: f32 = 12.; // rounded-xl
pub const R_XL: f32 = 16.; // rounded-2xl
pub const PILL: f32 = 999.;

pub const SIDEBAR_W: f32 = 256.;
pub const INSPECTOR_W: f32 = 308.;
pub const TOPBAR_H: f32 = 60.;
pub const STATUS_H: f32 = 38.;

pub const FONT: &str = "Inter";

/// Inter (OFL), bundled so the app looks the same on Windows, macOS and Linux.
pub fn load_fonts(cx: &mut App) {
    let fonts: Vec<std::borrow::Cow<'static, [u8]>> = vec![
        include_bytes!("../assets/fonts/Inter-Regular.ttf").as_slice().into(),
        include_bytes!("../assets/fonts/Inter-Medium.ttf").as_slice().into(),
        include_bytes!("../assets/fonts/Inter-SemiBold.ttf").as_slice().into(),
        include_bytes!("../assets/fonts/Inter-Bold.ttf").as_slice().into(),
    ];
    if let Err(e) = cx.text_system().add_fonts(fonts) {
        log::warn!("could not load Inter: {e:#}");
    }
}

pub fn hex(s: &str) -> Rgba {
    let v = u32::from_str_radix(s.trim_start_matches('#'), 16).unwrap_or(0x888888);
    rgb(v)
}

/// Blend `a` over `b` by `t` (0 = b, 1 = a). Used for intent tints like
/// Restate's `color-mix(blue-500 14%, surface)`.
pub fn mix(a: Rgba, b: Rgba, t: f32) -> Rgba {
    Rgba { r: a.r * t + b.r * (1. - t), g: a.g * t + b.g * (1. - t), b: a.b * t + b.b * (1. - t), a: 1. }
}

pub fn with_alpha(c: Rgba, a: f32) -> Rgba {
    Rgba { a, ..c }
}

/// Restate's primary button fill: `bg-linear-to-b from-accent/90 to-accent`.
pub fn accent_gradient() -> Background {
    linear_gradient(180., linear_color_stop(rgb(0x2c6dfc), 0.), linear_color_stop(c::accent(), 1.))
}

/// A stack of prints peeking out of a shoebox, drawn with GPUI primitives.
pub fn shoebox_mark(size: f32) -> Div {
    let u = size / 40.;
    let gradient = |angle, from, to| {
        linear_gradient(angle, linear_color_stop(rgb(from), 0.), linear_color_stop(rgb(to), 1.))
    };
    let print = |x: f32, y: f32, color: u32| {
        div().absolute().left(px(x * u)).top(px(y * u))
            .w(px(16. * u)).h(px(15. * u)).rounded(px(3. * u))
            .bg(rgb(color)).border_1().border_color(rgba(0xffffff66))
    };
    div().relative().flex_none().size(px(size)).rounded(px(13. * u))
        .bg(gradient(135., 0x7473f5, 0x3548ae))
        .border_1().border_color(rgba(0xffffff33))
        .child(print(7., 9., 0xffc582))
        .child(print(16., 6., 0x83eed9))
        .child(div().absolute().left(px(25. * u)).top(px(9. * u))
            .size(px(4. * u)).rounded_full().bg(rgb(0xffffed)))
        .child(div().absolute().left(px(6. * u)).right(px(6. * u)).bottom(px(6. * u))
            .h(px(15. * u)).rounded(px(5. * u))
            .bg(gradient(180., 0xffa8ca, 0xe978ad))
            .border_1().border_color(rgba(0xffffff55))
            .child(div().absolute().top(px(5. * u)).left(px(8. * u)).right(px(8. * u))
                .h(px(3. * u)).rounded_full().bg(rgb(0x8e3768))))
}

/// A quick lift, overshoot, and settle. Only used for short, one-shot feedback.
pub fn settle(t: f32) -> f32 {
    let x = t - 1.;
    1. + x * x * (2.4 * x + 1.4)
}

fn sh(y: f32, blur: f32, spread: f32, alpha: f32) -> BoxShadow {
    BoxShadow {
        color: hsla(0., 0., 0., alpha),
        offset: point(px(0.), px(y)),
        blur_radius: px(blur),
        spread_radius: px(spread),
        inset: false,
    }
}

/// Tailwind `shadow-xs`.
pub fn shadow_xs() -> Vec<BoxShadow> {
    vec![sh(1., 2., 0., 0.18)]
}

/// Tailwind `shadow-lg`, used by Restate's floating toolbar.
pub fn shadow_lg() -> Vec<BoxShadow> {
    vec![sh(10., 15., -3., 0.25), sh(4., 6., -4., 0.25)]
}

/// Restate's `--overlay-shadow` (dark) for menus and dialogs.
pub fn soft_shadow() -> Vec<BoxShadow> {
    vec![sh(10., 24., -6., 0.32), sh(2., 6., -2., 0.24)]
}

/// Restate's `--lens-shadow`: an accent ring plus a soft accent glow. Used for
/// the selected photo.
pub fn lens_shadow() -> Vec<BoxShadow> {
    let a = c::accent_vivid();
    vec![
        BoxShadow { color: with_alpha(a, 0.85).into(), offset: point(px(0.), px(0.)), blur_radius: px(0.), spread_radius: px(2.), inset: false },
        BoxShadow { color: with_alpha(a, 0.30).into(), offset: point(px(0.), px(2.)), blur_radius: px(10.), spread_radius: px(2.), inset: false },
    ]
}

/// A rounded card: `rounded-xl border bg-surface shadow-xs`.
pub fn card() -> Div {
    div().bg(c::surface()).border_1().border_color(c::border()).rounded(px(R_LG)).shadow(shadow_xs())
}

/// Restate's nested section: a dim outer shell (`rounded-xl p-0.5`) holding a
/// title and an inner surface card.
pub fn section(title: impl Into<SharedString>, inner: Div) -> Div {
    div()
        .flex_none()
        .flex()
        .flex_col()
        .p(px(2.))
        .rounded(px(R_LG))
        .bg(c::overlay())
        .border_1()
        .border_color(c::border_muted())
        .child(
            div()
                .px_2p5()
                .pt_1p5()
                .pb_1p5()
                .text_size(px(12.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(c::text3())
                .child(title.into()),
        )
        .child(
            inner
                .rounded(px(R_LG - 2.))
                .bg(c::surface())
                .border_1()
                .border_color(c::border())
                .shadow(shadow_xs()),
        )
}

/// A button. Restate uses `rounded-xl` buttons, not pills: a blue gradient with
/// a 1 px top highlight for primary, a raised slate fill for secondary.
pub fn pill(id: impl Into<ElementId>, label: impl Into<SharedString>, primary: bool) -> Stateful<Div> {
    let base = div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .gap_1p5()
        .h(px(32.))
        .px(px(14.))
        .rounded(px(R_LG))
        .border_1()
        .text_size(px(13.))
        .font_weight(FontWeight::MEDIUM)
        .cursor_pointer()
        .whitespace_nowrap()
        .child(label.into());
    if primary {
        base.bg(accent_gradient())
            .border_color(c::border_tint())
            .text_color(rgb(0xffffff))
            .shadow(vec![
                BoxShadow { color: hsla(0., 0., 1., 0.12), offset: point(px(0.), px(1.)), blur_radius: px(0.), spread_radius: px(0.), inset: true },
                sh(1., 2., 0., 0.3),
            ])
            .hover(|s| s.bg(c::accent_vivid()))
            .active(|s| s.bg(rgb(0x1447e6)))
    } else {
        base.bg(c::raised())
            .border_color(c::border_tint())
            .text_color(c::text())
            .shadow(shadow_xs())
            .hover(|s| s.bg(rgb(0x444a56)))
            .active(|s| s.bg(rgb(0x4c535f)))
    }
}

/// A small badge-style control for filters and tags: `rounded-lg px-2 text-xs`.
/// Neutral when inactive; accent-tinted with an accent hairline when active.
pub fn chip(id: impl Into<ElementId>, label: impl Into<SharedString>, active: bool) -> Stateful<Div> {
    let d = div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .gap_1()
        .h(px(26.))
        .px_2()
        .rounded(px(R_MD))
        .border_1()
        .text_size(px(12.))
        .font_weight(FontWeight::MEDIUM)
        .cursor_pointer()
        .whitespace_nowrap()
        .child(label.into());
    if active {
        d.bg(c::accent_subtle()).border_color(c::accent_border()).text_color(c::accent_strong()).hover(|s| s.bg(c::accent_muted()))
    } else {
        d.bg(c::subtle()).border_color(c::border_tint()).text_color(c::text3()).hover(|s| s.bg(c::muted_bg()).text_color(c::text()))
    }
}

/// A static badge with an intent colour (`bg-*-subtle text-*-strong`).
pub fn badge(text: impl Into<SharedString>, fg: Rgba, bg: Rgba) -> Div {
    div()
        .flex_none()
        .px_1p5()
        .rounded(px(R_SM))
        .border_1()
        .border_color(with_alpha(fg, 0.18))
        .bg(bg)
        .text_size(px(11.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(fg)
        .child(text.into())
}

/// Small group label, as in Restate's sidebar: sentence case, subtle, medium.
pub fn label(text: impl Into<SharedString>) -> Div {
    div().text_size(px(11.5)).font_weight(FontWeight::MEDIUM).text_color(c::subtle_text()).child(text.into())
}

/// A key/value tile for camera numbers, e.g. "ISO" over "800".
pub fn stat(k: impl Into<SharedString>, v: impl Into<SharedString>) -> Div {
    div()
        .flex()
        .flex_col()
        .gap_0p5()
        .min_w(px(76.))
        .px_2p5()
        .py_1p5()
        .rounded(px(R_MD))
        .bg(c::subtle())
        .border_1()
        .border_color(c::border_muted())
        .child(div().text_size(px(10.5)).text_color(c::subtle_text()).child(k.into()))
        .child(div().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).text_color(c::text()).child(v.into()))
}

pub fn dot(color: impl Into<Hsla>, size: f32) -> Div {
    div().flex_none().size(px(size)).rounded(px(PILL)).bg(color.into())
}

/// A status dot with a soft halo, like Restate's deployment status.
pub fn status_dot(color: Rgba) -> Div {
    div()
        .flex_none()
        .size(px(14.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(PILL))
        .bg(with_alpha(color, 0.18))
        .child(dot(color, 6.))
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
