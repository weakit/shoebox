//! Plain domain types shared by the indexer and the UI.

use serde::{Deserialize, Serialize};

pub type AssetId = i64;

macro_rules! int_enum {
    ($(#[$m:meta])* $name:ident { $($variant:ident = $val:expr),+ $(,)? }) => {
        $(#[$m])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
        pub enum $name {
            #[default]
            $($variant),+
        }
        impl $name {
            pub const ALL: &'static [$name] = &[$($name::$variant),+];
            pub fn to_i64(self) -> i64 { match self { $($name::$variant => $val),+ } }
            pub fn from_i64(v: i64) -> Self {
                match v { $($val => $name::$variant,)+ _ => Self::default() }
            }
        }
    };
}

int_enum!(
    /// What kind of file backs an asset.
    AssetKind { Other = 0, Jpeg = 1, Raw = 2, Png = 3, Heic = 4, Tiff = 5, Webp = 6 }
);

impl AssetKind {
    pub fn from_ext(ext: &str) -> Option<Self> {
        let e = ext.to_ascii_lowercase();
        Some(match e.as_str() {
            "jpg" | "jpeg" | "jpe" => AssetKind::Jpeg,
            "png" => AssetKind::Png,
            "heic" | "heif" | "hif" => AssetKind::Heic,
            "tif" | "tiff" => AssetKind::Tiff,
            "webp" => AssetKind::Webp,
            "cr2" | "cr3" | "crw" | "nef" | "nrw" | "arw" | "srf" | "sr2" | "raf" | "orf"
            | "rw2" | "pef" | "dng" | "srw" | "x3f" | "3fr" | "iiq" | "erf" | "mef" | "mos"
            | "kdc" | "dcr" | "rwl" => AssetKind::Raw,
            _ => return None,
        })
    }

    pub fn label(self) -> &'static str {
        match self {
            AssetKind::Other => "Other",
            AssetKind::Jpeg => "JPEG",
            AssetKind::Raw => "RAW",
            AssetKind::Png => "PNG",
            AssetKind::Heic => "HEIC",
            AssetKind::Tiff => "TIFF",
            AssetKind::Webp => "WebP",
        }
    }
}

int_enum!(
    /// Lightroom-style pick / reject flag.
    Flag { None = 0, Pick = 1, Reject = 2 }
);

int_enum!(
    ColorLabel { None = 0, Red = 1, Yellow = 2, Green = 3, Blue = 4, Purple = 5 }
);

impl ColorLabel {
    pub fn hex(self) -> u32 {
        match self {
            ColorLabel::None => 0x00000000,
            ColorLabel::Red => 0xff5c6c,
            ColorLabel::Yellow => 0xffc94d,
            ColorLabel::Green => 0x4ade80,
            ColorLabel::Blue => 0x60a5fa,
            ColorLabel::Purple => 0xb38cff,
        }
    }
}

int_enum!(
    ThingKind { Custom = 0, Person = 1, Animal = 2, Object = 3, Place = 4 }
);

impl ThingKind {
    pub fn label(self) -> &'static str {
        match self {
            ThingKind::Custom => "Tag",
            ThingKind::Person => "Person",
            ThingKind::Animal => "Animal",
            ThingKind::Object => "Object",
            ThingKind::Place => "Place",
        }
    }
}

int_enum!(
    CollectionKind { Manual = 0, Ephemeral = 1, Smart = 2 }
);

int_enum!(
    SpreeStatus { Active = 0, Completed = 1 }
);

int_enum!(
    /// How far the indexer has processed an asset. Stages run in order.
    IndexStage { Discovered = 0, Metadata = 1, Thumbnails = 2, Analysed = 3, Failed = 99 }
);

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Device {
    pub id: String,
    pub name: String,
    pub os: String,
    pub last_seen: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Source {
    pub id: String,
    pub name: String,
    pub device_id: String,
    pub root_path: String,
    pub removable: bool,
    pub added_at: i64,
    pub last_scan: Option<i64>,
}

/// The light row the grid needs. Kept small: the grid may hold 100k of these.
#[derive(Debug, Clone)]
pub struct GridItem {
    pub id: AssetId,
    pub kind: AssetKind,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub orientation: u8,
    pub rating: u8,
    pub flag: Flag,
    pub color_label: ColorLabel,
    pub thumbhash: Option<Vec<u8>>,
    pub taken_at: Option<i64>,
    pub stage: IndexStage,
    /// Has a RAW sibling (for a JPEG) or a JPEG sibling (for a RAW).
    pub paired: bool,
}

/// Everything the inspector shows about one asset.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AssetDetail {
    pub id: AssetId,
    pub content_hash: Option<String>,
    pub kind: AssetKind,
    pub file_size: u64,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub orientation: u8,
    pub taken_at: Option<i64>,
    pub camera_make: Option<String>,
    pub camera_model: Option<String>,
    pub lens: Option<String>,
    pub iso: Option<u32>,
    pub aperture: Option<f64>,
    pub shutter: Option<f64>,
    pub focal_length: Option<f64>,
    pub gps: Option<(f64, f64)>,
    pub rating: u8,
    pub flag: Flag,
    pub color_label: ColorLabel,
    pub palette: Vec<String>,
    pub hue: Option<f64>,
    pub sharpness: Option<f64>,
    pub stage: IndexStage,
    pub files: Vec<FileLocation>,
    pub things: Vec<Thing>,
    /// Custom and spree collections this photo is in (directly or through a link).
    pub collections: Vec<(i64, String)>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct FileLocation {
    pub file_id: i64,
    pub source_id: String,
    pub rel_path: String,
    /// Folder collection the file lives in ('' = source root).
    pub dir: String,
    pub file_name: String,
    pub abs_path: String,
    pub size: u64,
}

/// Metadata extracted by the indexer's metadata stage.
#[derive(Debug, Clone, Default)]
pub struct ExtractedMeta {
    pub content_hash: String,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub orientation: u8,
    pub taken_at: Option<i64>,
    pub camera_make: Option<String>,
    pub camera_model: Option<String>,
    pub lens: Option<String>,
    pub iso: Option<u32>,
    pub aperture: Option<f64>,
    pub shutter: Option<f64>,
    pub focal_length: Option<f64>,
    pub gps: Option<(f64, f64)>,
    pub pair_key: Option<String>,
}

/// Visual analysis results from the thumbnail stage.
#[derive(Debug, Clone, Default)]
pub struct Analysis {
    pub thumbhash: Vec<u8>,
    pub palette: Vec<String>,
    pub hue: Option<f64>,
    pub phash: u64,
    pub sharpness: f64,
    pub width: Option<u32>,
    pub height: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Thing {
    pub id: i64,
    pub name: String,
    pub kind: ThingKind,
    pub count: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Collection {
    pub id: i64,
    pub uid: String,
    pub name: String,
    pub kind: CollectionKind,
    pub description: String,
    pub drive_link: Option<String>,
    pub spree_id: Option<i64>,
    pub created_at: i64,
    pub count: u32,
    pub cover: Option<AssetId>,
}

/// A folder collection: system-assigned from where files live, never edited.
/// A photo in `C/A` belongs to the folder collections `A` and `C` (and the root).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct FolderRef {
    pub source_id: String,
    /// '/'-separated path relative to the source root; '' is the root itself.
    pub dir: String,
}

impl FolderRef {
    pub fn new(source_id: impl Into<String>, dir: impl Into<String>) -> Self {
        Self { source_id: source_id.into(), dir: dir.into() }
    }

    pub fn root(source_id: impl Into<String>) -> Self {
        Self::new(source_id, "")
    }

    pub fn name(&self) -> &str {
        self.dir.rsplit('/').next().unwrap_or("")
    }

    pub fn parent(&self) -> Option<FolderRef> {
        if self.dir.is_empty() {
            return None;
        }
        Some(FolderRef::new(self.source_id.clone(), self.dir.rsplit_once('/').map(|x| x.0).unwrap_or("")))
    }

    pub fn child(&self, name: &str) -> FolderRef {
        if self.dir.is_empty() {
            FolderRef::new(self.source_id.clone(), name)
        } else {
            FolderRef::new(self.source_id.clone(), format!("{}/{name}", self.dir))
        }
    }

    /// Ancestors from the root down, excluding self.
    pub fn ancestors(&self) -> Vec<FolderRef> {
        let mut out = vec![];
        let mut cur = self.parent();
        while let Some(p) = cur {
            cur = p.parent();
            out.push(p);
        }
        out.reverse();
        out
    }
}

/// What a custom collection includes besides individual photos.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum LinkTarget {
    Folder(FolderRef),
    Collection(i64),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CollectionLink {
    pub id: i64,
    pub collection_id: i64,
    pub target: LinkTarget,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Spree {
    pub id: i64,
    pub uid: String,
    pub name: String,
    pub status: SpreeStatus,
    pub cursor: i64,
    pub total: u32,
    pub decided: u32,
    pub created_at: i64,
    pub updated_at: i64,
    pub buckets: Vec<SpreeBucket>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SpreeBucket {
    pub id: i64,
    pub name: String,
    pub key: String,
    pub color: String,
    pub position: i64,
    pub collection_id: i64,
    pub count: u32,
    pub saved: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NewBucket {
    pub name: String,
    pub key: String,
    pub color: String,
}

impl NewBucket {
    pub fn new(name: &str, key: &str, color: &str) -> Self {
        Self { name: name.into(), key: key.into(), color: color.into() }
    }

    /// The classic two-way swipe: left rejects, right keeps.
    pub fn swipe_pair() -> Vec<NewBucket> {
        vec![NewBucket::new("Nope", "left", "#ff5c6c"), NewBucket::new("Keep", "right", "#4ade80")]
    }
}

/// Counts for the sidebar and status bar.
#[derive(Debug, Clone, Default)]
pub struct LibraryStats {
    pub total: u64,
    pub pending_metadata: u64,
    pub pending_thumbs: u64,
    pub pending_analysis: u64,
    pub failed: u64,
    /// Photos not in any collection yet: what the desktop still shows.
    pub unsorted: u64,
    pub picks: u64,
    pub rejects: u64,
}
