//! Typed photo query: filters + sort, compiled to SQL over `assets a`.
//!
//! The UI renders each [`Filter`] as a removable chip. Queries serialize to JSON
//! so smart collections and sprees can store them.

use crate::model::{AssetKind, ColorLabel, Flag};
use rusqlite::types::Value;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Filter {
    /// Capture time within [from, to] (unix millis, inclusive).
    DateRange { from: Option<i64>, to: Option<i64> },
    Camera(String),
    Lens(String),
    Iso { min: Option<u32>, max: Option<u32> },
    Aperture { min: Option<f64>, max: Option<f64> },
    /// Seconds.
    Shutter { min: Option<f64>, max: Option<f64> },
    Focal { min: Option<f64>, max: Option<f64> },
    MinRating(u8),
    ExactRating(u8),
    Flag(Flag),
    ColorLabel(ColorLabel),
    Kind(AssetKind),
    /// Not in any custom or spree collection yet (what the desktop shows).
    Unsorted,
    Thing(i64),
    /// Resolved membership of a custom or spree collection.
    Collection(i64),
    /// A folder collection. `recursive` includes every subfolder; otherwise only
    /// photos directly inside it (the Explorer view).
    Folder { source_id: String, dir: String, recursive: bool },
    Source(String),
    /// Only assets with at least one file on one of these (currently online) sources.
    OnSources(Vec<String>),
    /// Dominant hue within `tolerance` degrees of `hue`.
    Hue { hue: f64, tolerance: f64 },
    /// Greyscale / desaturated images (no dominant hue).
    Monochrome,
    /// Has a near-duplicate (same dHash bucket) elsewhere in the library.
    HasDuplicates,
    MinSharpness(f64),
    /// Free text over file path, camera, lens, thing and collection names.
    Text(String),
    /// Explicit id list (used by sprees and selections).
    Ids(Vec<i64>),
}

impl Filter {
    /// Short label for the filter chip.
    pub fn label(&self) -> String {
        fn range<T: std::fmt::Display>(min: &Option<T>, max: &Option<T>, unit: &str) -> String {
            match (min, max) {
                (Some(a), Some(b)) => format!("{a}–{b}{unit}"),
                (Some(a), None) => format!("≥ {a}{unit}"),
                (None, Some(b)) => format!("≤ {b}{unit}"),
                (None, None) => "any".into(),
            }
        }
        match self {
            Filter::DateRange { .. } => "Date range".into(),
            Filter::Camera(c) => format!("Camera: {c}"),
            Filter::Lens(l) => format!("Lens: {l}"),
            Filter::Iso { min, max } => format!("ISO {}", range(min, max, "")),
            Filter::Aperture { min, max } => format!("f/{}", range(min, max, "")),
            Filter::Shutter { min, max } => format!("Shutter {}", range(min, max, "s")),
            Filter::Focal { min, max } => format!("Focal {}", range(min, max, "mm")),
            Filter::MinRating(r) => format!("{}★ +", r),
            Filter::ExactRating(0) => "Unrated".into(),
            Filter::ExactRating(r) => format!("{}★", r),
            Filter::Flag(Flag::Pick) => "Picks".into(),
            Filter::Flag(Flag::Reject) => "Rejects".into(),
            Filter::Flag(Flag::None) => "Unflagged".into(),
            Filter::ColorLabel(c) => format!("Label: {c:?}"),
            Filter::Kind(k) => k.label().into(),
            Filter::Unsorted => "Not in a collection".into(),
            Filter::Thing(_) => "Thing".into(),
            Filter::Collection(_) => "Collection".into(),
            Filter::Folder { dir, .. } => {
                format!("Folder: {}", if dir.is_empty() { "/" } else { dir.rsplit('/').next().unwrap_or(dir) })
            }
            Filter::Source(_) => "Source".into(),
            Filter::OnSources(_) => "Available here".into(),
            Filter::Hue { hue, .. } => format!("Colour {:.0}°", hue),
            Filter::Monochrome => "Monochrome".into(),
            Filter::HasDuplicates => "Has duplicates".into(),
            Filter::MinSharpness(_) => "Sharp".into(),
            Filter::Text(t) => format!("“{t}”"),
            Filter::Ids(ids) => format!("{} photos", ids.len()),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum SortKey {
    #[default]
    CaptureTime,
    Added,
    FileName,
    Rating,
    Sharpness,
    Hue,
    FileSize,
}

impl SortKey {
    pub const ALL: &'static [SortKey] = &[
        SortKey::CaptureTime,
        SortKey::Added,
        SortKey::FileName,
        SortKey::Rating,
        SortKey::Sharpness,
        SortKey::Hue,
        SortKey::FileSize,
    ];

    pub fn label(self) -> &'static str {
        match self {
            SortKey::CaptureTime => "Capture time",
            SortKey::Added => "Date added",
            SortKey::FileName => "File name",
            SortKey::Rating => "Rating",
            SortKey::Sharpness => "Sharpness",
            SortKey::Hue => "Colour",
            SortKey::FileSize => "File size",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct Query {
    pub filters: Vec<Filter>,
    pub sort: SortKey,
    pub descending: bool,
    /// When true, the JPEG of a RAW+JPEG pair is hidden (the RAW represents the shot).
    pub collapse_pairs: bool,
}

/// SQL that hides the JPEG half of a RAW+JPEG pair (the RAW represents the shot).
pub fn collapse_pairs_clause() -> String {
    format!(
        "NOT (a.kind = {} AND a.pair_key IS NOT NULL AND EXISTS \
         (SELECT 1 FROM assets r WHERE r.pair_key = a.pair_key AND r.kind = {} AND r.deleted = 0))",
        AssetKind::Jpeg.to_i64(),
        AssetKind::Raw.to_i64()
    )
}

/// `col` is `dir` or a folder below it. `dir_ph` is a bound, non-empty dir.
/// Uses substr rather than LIKE so `%` and `_` in folder names need no escaping.
pub fn folder_prefix(col: &str, dir_ph: &str) -> String {
    format!("({col} = {dir_ph} OR substr({col}, 1, length({dir_ph}) + 1) = {dir_ph} || '/')")
}

pub struct CompiledQuery {
    pub where_sql: String,
    pub order_sql: String,
    pub params: Vec<Value>,
}

impl Query {
    pub fn new() -> Self {
        Self { collapse_pairs: true, ..Default::default() }
    }

    pub fn with(mut self, f: Filter) -> Self {
        self.filters.push(f);
        self
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string(self).expect("query serializes")
    }

    pub fn from_json(s: &str) -> anyhow::Result<Self> {
        Ok(serde_json::from_str(s)?)
    }

    pub fn compile(&self) -> CompiledQuery {
        let mut clauses: Vec<String> = vec!["a.deleted = 0".into()];
        let mut params: Vec<Value> = Vec::new();

        fn p(params: &mut Vec<Value>, v: impl Into<Value>) -> String {
            params.push(v.into());
            format!("?{}", params.len())
        }

        fn range_f(
            clauses: &mut Vec<String>,
            params: &mut Vec<Value>,
            col: &str,
            min: Option<f64>,
            max: Option<f64>,
        ) {
            if let Some(v) = min {
                let ph = p(params, v);
                clauses.push(format!("a.{col} >= {ph} - 1e-9"));
            }
            if let Some(v) = max {
                let ph = p(params, v);
                clauses.push(format!("a.{col} <= {ph} + 1e-9"));
            }
        }

        for f in &self.filters {
            match f {
                Filter::DateRange { from, to } => {
                    if let Some(v) = from {
                        let ph = p(&mut params, *v);
                        clauses.push(format!("a.taken_at >= {ph}"));
                    }
                    if let Some(v) = to {
                        let ph = p(&mut params, *v);
                        clauses.push(format!("a.taken_at <= {ph}"));
                    }
                }
                Filter::Camera(c) => {
                    let ph = p(&mut params, c.clone());
                    clauses.push(format!("a.camera_model = {ph}"));
                }
                Filter::Lens(l) => {
                    let ph = p(&mut params, l.clone());
                    clauses.push(format!("a.lens = {ph}"));
                }
                Filter::Iso { min, max } => range_f(
                    &mut clauses,
                    &mut params,
                    "iso",
                    min.map(f64::from),
                    max.map(f64::from),
                ),
                Filter::Aperture { min, max } => {
                    range_f(&mut clauses, &mut params, "aperture", *min, *max)
                }
                Filter::Shutter { min, max } => {
                    range_f(&mut clauses, &mut params, "shutter", *min, *max)
                }
                Filter::Focal { min, max } => {
                    range_f(&mut clauses, &mut params, "focal_length", *min, *max)
                }
                Filter::MinRating(r) => {
                    let ph = p(&mut params, *r as i64);
                    clauses.push(format!("a.rating >= {ph}"));
                }
                Filter::ExactRating(r) => {
                    let ph = p(&mut params, *r as i64);
                    clauses.push(format!("a.rating = {ph}"));
                }
                Filter::Flag(fl) => {
                    let ph = p(&mut params, fl.to_i64());
                    clauses.push(format!("a.flag = {ph}"));
                }
                Filter::ColorLabel(c) => {
                    let ph = p(&mut params, c.to_i64());
                    clauses.push(format!("a.color_label = {ph}"));
                }
                Filter::Kind(k) => {
                    let ph = p(&mut params, k.to_i64());
                    clauses.push(format!("a.kind = {ph}"));
                }
                Filter::Unsorted => clauses.push(
                    "NOT EXISTS (SELECT 1 FROM collection_members m WHERE m.asset_id = a.id)".into(),
                ),
                Filter::Thing(id) => {
                    let ph = p(&mut params, *id);
                    clauses.push(format!(
                        "EXISTS (SELECT 1 FROM asset_things at WHERE at.asset_id = a.id AND at.thing_id = {ph})"
                    ));
                }
                Filter::Collection(id) => {
                    let ph = p(&mut params, *id);
                    clauses.push(format!(
                        "EXISTS (SELECT 1 FROM collection_members m WHERE m.asset_id = a.id AND m.collection_id = {ph})"
                    ));
                }
                Filter::Folder { source_id, dir, recursive } => {
                    let s = p(&mut params, source_id.clone());
                    let d = p(&mut params, dir.clone());
                    let dir_match = if !*recursive {
                        format!("f.dir = {d}")
                    } else if dir.is_empty() {
                        format!("{d} = ''") // the root: every folder of the source
                    } else {
                        folder_prefix("f.dir", &d)
                    };
                    clauses.push(format!(
                        "EXISTS (SELECT 1 FROM files f WHERE f.asset_id = a.id AND f.deleted = 0 \
                         AND f.source_id = {s} AND {dir_match})"
                    ));
                }
                Filter::Source(id) => {
                    let ph = p(&mut params, id.clone());
                    clauses.push(format!(
                        "EXISTS (SELECT 1 FROM files f WHERE f.asset_id = a.id AND f.deleted = 0 AND f.source_id = {ph})"
                    ));
                }
                Filter::OnSources(ids) => {
                    if ids.is_empty() {
                        clauses.push("0".into());
                    } else {
                        let phs: Vec<String> =
                            ids.iter().map(|id| p(&mut params, id.clone())).collect();
                        clauses.push(format!(
                            "EXISTS (SELECT 1 FROM files f WHERE f.asset_id = a.id AND f.deleted = 0 AND f.source_id IN ({}))",
                            phs.join(",")
                        ));
                    }
                }
                Filter::Hue { hue, tolerance } => {
                    // Circular distance on the hue wheel.
                    let h = p(&mut params, *hue);
                    let t = p(&mut params, *tolerance);
                    clauses.push(format!(
                        "a.hue IS NOT NULL AND min(abs(a.hue - {h}), 360 - abs(a.hue - {h})) <= {t}"
                    ));
                }
                Filter::Monochrome => {
                    clauses.push("a.hue IS NULL AND a.stage >= 2 AND a.stage != 99".into())
                }
                Filter::HasDuplicates => clauses.push(
                    "a.phash IS NOT NULL AND EXISTS (SELECT 1 FROM assets d WHERE d.phash = a.phash \
                     AND d.id != a.id AND d.deleted = 0)"
                        .into(),
                ),
                Filter::MinSharpness(s) => {
                    let ph = p(&mut params, *s);
                    clauses.push(format!("a.sharpness >= {ph}"));
                }
                Filter::Text(t) => {
                    let like = format!("%{}%", t.replace('%', "\\%").replace('_', "\\_"));
                    let ph = p(&mut params, like);
                    clauses.push(format!(
                        "(a.camera_model LIKE {ph} ESCAPE '\\' OR a.camera_make LIKE {ph} ESCAPE '\\' \
                         OR a.lens LIKE {ph} ESCAPE '\\' \
                         OR EXISTS (SELECT 1 FROM files f WHERE f.asset_id = a.id AND f.rel_path LIKE {ph} ESCAPE '\\') \
                         OR EXISTS (SELECT 1 FROM asset_things at JOIN things t ON t.id = at.thing_id \
                                    WHERE at.asset_id = a.id AND t.name LIKE {ph} ESCAPE '\\') \
                         OR EXISTS (SELECT 1 FROM collection_members m JOIN collections c ON c.id = m.collection_id \
                                    WHERE m.asset_id = a.id AND c.name LIKE {ph} ESCAPE '\\'))"
                    ));
                }
                Filter::Ids(ids) => {
                    if ids.is_empty() {
                        clauses.push("0".into());
                    } else {
                        // Ids are integers, inlining is safe and avoids the 32k param limit.
                        let list: Vec<String> = ids.iter().map(|i| i.to_string()).collect();
                        clauses.push(format!("a.id IN ({})", list.join(",")));
                    }
                }
            }
        }

        if self.collapse_pairs {
            clauses.push(collapse_pairs_clause());
        }

        let dir = if self.descending { "DESC" } else { "ASC" };
        let order_sql = match self.sort {
            SortKey::CaptureTime => {
                format!("a.taken_at IS NULL, a.taken_at {dir}, a.id {dir}")
            }
            SortKey::Added => format!("a.added_at {dir}, a.id {dir}"),
            SortKey::FileName => format!(
                "(SELECT min(f.file_name) FROM files f WHERE f.asset_id = a.id) COLLATE NOCASE {dir}, a.id {dir}"
            ),
            SortKey::Rating => format!("a.rating {dir}, a.taken_at {dir}, a.id {dir}"),
            SortKey::Sharpness => format!("a.sharpness IS NULL, a.sharpness {dir}, a.id {dir}"),
            SortKey::Hue => format!("a.hue IS NULL, a.hue {dir}, a.id {dir}"),
            SortKey::FileSize => format!("a.file_size {dir}, a.id {dir}"),
        };

        CompiledQuery { where_sql: clauses.join(" AND "), order_sql, params }
    }
}
