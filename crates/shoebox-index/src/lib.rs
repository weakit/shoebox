//! Shoebox indexer: everything that touches pixels or the file system.

pub mod analyze;
pub mod decode;
pub mod engine;
pub mod fileops;
pub mod image_buf;
pub mod meta;
pub mod scan;
pub mod thumbs;

pub use engine::{decode_oriented, online_sources, Command, Config, Event, Indexer, Oriented};
pub use image_buf::Rgb8;
pub use thumbs::ThumbStore;
