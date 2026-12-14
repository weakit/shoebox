//! Shoebox core: the catalog database and everything that reasons about it.
//! No UI and no image decoding live here, so it is fast to test.

pub mod catalog;
pub mod hlc;
pub mod model;
pub mod query;

pub use catalog::{Catalog, DiscoveredFile, UpsertStats, Work};
pub use model::*;
pub use query::{Filter, Query, SortKey};

#[cfg(test)]
mod tests;
