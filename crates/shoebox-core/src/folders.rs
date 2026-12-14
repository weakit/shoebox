//! Folder collections of one source, as a tree with counts and cover photos.
//!
//! Built from `(dir, asset, sorted)` rows. Counts are recursive: a folder's
//! `total` includes everything below it, which is what a folder tile shows and
//! what "this folder as a collection" means. `unsorted` counts photos that are
//! in no custom or spree collection yet; the desktop hides folders where it is 0.

use crate::model::{AssetId, FolderRef};
use std::collections::{HashMap, HashSet};

/// How many cover photos a folder tile keeps.
pub const COVERS: usize = 4;

#[derive(Debug, Clone, Default)]
pub struct FolderNode {
    pub dir: String,
    pub name: String,
    pub parent: Option<usize>,
    pub children: Vec<usize>,
    /// Photos directly in this folder.
    pub direct: u32,
    pub direct_unsorted: u32,
    /// Photos in this folder and every folder below it.
    pub total: u32,
    pub unsorted: u32,
    /// Newest photos first (in the order rows were given).
    pub covers: Vec<AssetId>,
    pub unsorted_covers: Vec<AssetId>,
}

#[derive(Debug, Clone)]
pub struct FolderTree {
    pub source_id: String,
    /// `nodes[0]` is the source root (dir "").
    pub nodes: Vec<FolderNode>,
    index: HashMap<String, usize>,
    /// Thumbhashes of cover photos, for instant placeholders.
    pub hashes: HashMap<AssetId, Vec<u8>>,
}

impl FolderTree {
    pub fn empty(source_id: &str) -> Self {
        let root = FolderNode { dir: String::new(), ..Default::default() };
        Self {
            source_id: source_id.to_string(),
            nodes: vec![root],
            index: HashMap::from([(String::new(), 0)]),
            hashes: HashMap::new(),
        }
    }

    /// Build from rows of `(dir, asset, sorted)`. An asset with several files in
    /// the source (duplicates) counts once per folder.
    pub fn build<I>(source_id: &str, rows: I) -> Self
    where
        I: IntoIterator<Item = (String, AssetId, bool)>,
    {
        let mut t = Self::empty(source_id);
        let rows: Vec<(usize, AssetId, bool)> =
            rows.into_iter().map(|(dir, a, sorted)| (t.ensure(&dir), a, sorted)).collect();

        let mut files_per_asset: HashMap<AssetId, u32> = HashMap::with_capacity(rows.len());
        for (_, a, _) in &rows {
            *files_per_asset.entry(*a).or_default() += 1;
        }
        // Only consulted for duplicated assets, which are rare.
        let mut counted: HashSet<(usize, AssetId)> = HashSet::new();
        let mut counted_direct = HashSet::new();

        for (leaf, a, sorted) in rows {
            let dup = files_per_asset[&a] > 1;
            if !dup || counted_direct.insert((leaf, a)) {
                t.nodes[leaf].direct += 1;
                if !sorted {
                    t.nodes[leaf].direct_unsorted += 1;
                }
            }
            let mut cur = Some(leaf);
            while let Some(i) = cur {
                if dup && !counted.insert((i, a)) {
                    break; // This asset was already counted here and in every ancestor.
                }
                let n = &mut t.nodes[i];
                n.total += 1;
                if n.covers.len() < COVERS {
                    n.covers.push(a);
                }
                if !sorted {
                    n.unsorted += 1;
                    if n.unsorted_covers.len() < COVERS {
                        n.unsorted_covers.push(a);
                    }
                }
                cur = n.parent;
            }
        }
        for i in 0..t.nodes.len() {
            let mut kids = std::mem::take(&mut t.nodes[i].children);
            kids.sort_by_cached_key(|&k| t.nodes[k].name.to_lowercase());
            t.nodes[i].children = kids;
        }
        t
    }

    /// Index of `dir`, creating it and any missing parents.
    fn ensure(&mut self, dir: &str) -> usize {
        if let Some(&i) = self.index.get(dir) {
            return i;
        }
        let (parent_dir, name) = dir.rsplit_once('/').unwrap_or(("", dir));
        let parent = self.ensure(parent_dir);
        let i = self.nodes.len();
        self.nodes.push(FolderNode {
            dir: dir.to_string(),
            name: name.to_string(),
            parent: Some(parent),
            ..Default::default()
        });
        self.nodes[parent].children.push(i);
        self.index.insert(dir.to_string(), i);
        i
    }

    pub fn get(&self, dir: &str) -> Option<&FolderNode> {
        self.index.get(dir).map(|&i| &self.nodes[i])
    }

    pub fn root(&self) -> &FolderNode {
        &self.nodes[0]
    }

    /// Subfolders of `dir`, by name. With `unsorted_only`, folders whose photos
    /// are all in collections already are left out.
    pub fn children(&self, dir: &str, unsorted_only: bool) -> Vec<&FolderNode> {
        let Some(&i) = self.index.get(dir) else { return vec![] };
        self.nodes[i]
            .children
            .iter()
            .map(|&k| &self.nodes[k])
            .filter(|n| n.total > 0 && (!unsorted_only || n.unsorted > 0))
            .collect()
    }

    pub fn folder_ref(&self, node: &FolderNode) -> FolderRef {
        FolderRef::new(self.source_id.clone(), node.dir.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows() -> Vec<(String, AssetId, bool)> {
        vec![
            ("C/A".into(), 1, false),
            ("C/A".into(), 2, true),
            ("C/B".into(), 3, false),
            ("C".into(), 4, false),
            ("".into(), 5, true),
            ("D/E/F".into(), 6, false),
        ]
    }

    #[test]
    fn counts_roll_up_to_every_ancestor() {
        let t = FolderTree::build("s", rows());
        let c = t.get("C").unwrap();
        assert_eq!((c.direct, c.total, c.unsorted), (1, 4, 3));
        let a = t.get("C/A").unwrap();
        assert_eq!((a.direct, a.total, a.unsorted, a.direct_unsorted), (2, 2, 1, 1));
        assert_eq!(t.root().total, 6);
        assert_eq!(t.root().direct, 1);
        // Intermediate folders with no files of their own exist.
        assert_eq!(t.get("D/E").unwrap().total, 1);
        assert_eq!(t.get("D/E").unwrap().direct, 0);
        assert_eq!(t.get("C/A").unwrap().name, "A");
    }

    #[test]
    fn children_hide_fully_sorted_folders_on_request() {
        let mut r = rows();
        r[0].2 = true; // everything in C/A is now in a collection
        let t = FolderTree::build("s", r);
        let names = |v: Vec<&FolderNode>| v.iter().map(|n| n.name.clone()).collect::<Vec<_>>();
        assert_eq!(names(t.children("C", false)), ["A", "B"]);
        assert_eq!(names(t.children("C", true)), ["B"]);
        assert_eq!(names(t.children("", true)), ["C", "D"]);
    }

    #[test]
    fn duplicates_count_once_per_folder() {
        let t = FolderTree::build("s", vec![("X/1".into(), 9, false), ("X/2".into(), 9, false), ("X/1".into(), 8, false)]);
        assert_eq!(t.get("X").unwrap().total, 2);
        assert_eq!(t.get("X/1").unwrap().total, 2);
        assert_eq!(t.get("X/2").unwrap().total, 1);
        assert_eq!(t.root().total, 2);
    }

    #[test]
    fn covers_are_capped_and_split_by_sorted() {
        let rows: Vec<_> = (0..10).map(|i| ("P".to_string(), i, i % 2 == 0)).collect();
        let t = FolderTree::build("s", rows);
        let p = t.get("P").unwrap();
        assert_eq!(p.covers, vec![0, 1, 2, 3]);
        assert_eq!(p.unsorted_covers, vec![1, 3, 5, 7]);
    }

    #[test]
    fn folder_ref_navigation() {
        let f = FolderRef::new("s", "C/A/x");
        assert_eq!(f.name(), "x");
        assert_eq!(f.parent().unwrap().dir, "C/A");
        assert_eq!(f.ancestors().iter().map(|a| a.dir.as_str()).collect::<Vec<_>>(), ["", "C", "C/A"]);
        assert_eq!(FolderRef::root("s").child("C").child("A").dir, "C/A");
        assert!(FolderRef::root("s").parent().is_none());
    }
}
