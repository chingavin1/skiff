//! Sync plan engine — ROADMAP-1.x item 5.1 (GAP-ANALYSIS: folder
//! sync/mirror, the top WinSCP-parity gap).
//!
//! Pure planning over two flat entry walks (`walk_local` / `walk_remote`
//! in the app map onto [`SyncEntry`]). The app executes the plan:
//! each [`PlanCopy`] becomes a transfer-queue item (kind by side — the
//! transfer machinery creates parent dirs, same contract as the
//! clipboard/paste expansion), deletes run deepest-first via the
//! recursive remove commands, tolerating already-missing paths.
//!
//! Modes:
//! - [`SyncMode::MirrorLeftToRight`] — right becomes an exact mirror of
//!   left: left wins conflicts, right-only entries are deleted.
//! - [`SyncMode::MirrorRightToLeft`] — mirror image.
//! - [`SyncMode::TwoWayUpdate`] — each side receives the other's
//!   unique/newer entries; newer mtime wins conflicts; NEVER deletes.
//!
//! Identity = relative path ('/'-separated). Sameness = equal size and
//! mtime within [`MTIME_TOLERANCE_MS`] (same tolerance as the directory
//! compare feature). Directories are never emitted as copy items (file
//! entries carry the nesting) but ARE delete targets in mirror mode;
//! file deletes under a deleted directory are filtered out to keep the
//! plan minimal.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SyncMode {
    MirrorLeftToRight,
    MirrorRightToLeft,
    TwoWayUpdate,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Side {
    Left,
    Right,
}

/// One entry from a flat walk, normalized for planning.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncEntry {
    pub rel: String,
    pub is_dir: bool,
    pub size: u64,
    pub modified_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanCopy {
    pub rel: String,
    pub from: Side,
    pub to: Side,
    pub size: u64,
    /// Directory entries copy as units — the executor expands them
    /// recursively (walk) into per-file transfer items.
    pub is_dir: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanDelete {
    pub rel: String,
    pub side: Side,
    pub is_dir: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncPlan {
    pub copies: Vec<PlanCopy>,
    pub deletes: Vec<PlanDelete>,
}

impl SyncPlan {
    pub fn is_empty(&self) -> bool {
        self.copies.is_empty() && self.deletes.is_empty()
    }
}

/// Sameness tolerance for mtimes — same value as directory compare.
const MTIME_TOLERANCE_MS: i64 = 2_000;

/// Build the sync plan. Deterministic: entries are processed in
/// sorted relative-path order.
pub fn plan(left: &[SyncEntry], right: &[SyncEntry], mode: SyncMode) -> SyncPlan {
    let mut l: HashMap<&str, &SyncEntry> = HashMap::new();
    for e in left {
        l.insert(e.rel.as_str(), e);
    }
    let mut r: HashMap<&str, &SyncEntry> = HashMap::new();
    for e in right {
        r.insert(e.rel.as_str(), e);
    }
    let mut keys: Vec<&str> = l.keys().chain(r.keys()).copied().collect();
    keys.sort();
    keys.dedup(); // paths present on both sides must be decided once

    let mut plan = SyncPlan::default();
    for k in keys {
        let le = l.get(k).copied();
        let re = r.get(k).copied();
        match (le, re) {
            (Some(a), Some(b)) => {
                // Directories on both sides: nesting rides along with
                // recursive transfer expansion; type mismatches are
                // skipped conservatively (surfaced by the UI later).
                if a.is_dir || b.is_dir {
                    continue;
                }
                if a.size == b.size && (a.modified_ms - b.modified_ms).abs() <= MTIME_TOLERANCE_MS {
                    continue; // same
                }
                let (from, size) = match mode {
                    SyncMode::MirrorLeftToRight => (Side::Left, a.size),
                    SyncMode::MirrorRightToLeft => (Side::Right, b.size),
                    SyncMode::TwoWayUpdate => {
                        // Equal mtimes with differing content are
                        // ambiguous — skip rather than guess.
                        if a.modified_ms == b.modified_ms {
                            continue;
                        }
                        if a.modified_ms > b.modified_ms {
                            (Side::Left, a.size)
                        } else {
                            (Side::Right, b.size)
                        }
                    }
                };
                plan.copies.push(PlanCopy {
                    rel: k.to_string(),
                    from,
                    to: if from == Side::Left { Side::Right } else { Side::Left },
                    size,
                    is_dir: false,
                });
            }
            (Some(a), None) => match mode {
                SyncMode::MirrorLeftToRight | SyncMode::TwoWayUpdate => {
                    plan.copies.push(PlanCopy {
                        rel: k.to_string(),
                        from: Side::Left,
                        to: Side::Right,
                        size: a.size,
                        is_dir: a.is_dir,
                    });
                }
                SyncMode::MirrorRightToLeft => plan.deletes.push(PlanDelete {
                    rel: k.to_string(),
                    side: Side::Left,
                    is_dir: a.is_dir,
                }),
            },
            (None, Some(b)) => match mode {
                SyncMode::MirrorRightToLeft | SyncMode::TwoWayUpdate => {
                    plan.copies.push(PlanCopy {
                        rel: k.to_string(),
                        from: Side::Right,
                        to: Side::Left,
                        size: b.size,
                        is_dir: b.is_dir,
                    });
                }
                SyncMode::MirrorLeftToRight => plan.deletes.push(PlanDelete {
                    rel: k.to_string(),
                    side: Side::Right,
                    is_dir: b.is_dir,
                }),
            },
            (None, None) => unreachable!(),
        }
    }

    // Mirror deletes: drop file deletes that live under a directory
    // already slated for (recursive) deletion — keeps the plan minimal.
    let dir_dels: Vec<String> = plan
        .deletes
        .iter()
        .filter(|d| d.is_dir)
        .map(|d| format!("{}/", d.rel))
        .collect();
    if !dir_dels.is_empty() {
        plan.deletes
            .retain(|d| d.is_dir || !dir_dels.iter().any(|p| d.rel.starts_with(p.as_str())));
    }

    plan
}

#[cfg(test)]
mod tests {
    use super::*;

    fn f(rel: &str, size: u64, mtime: i64) -> SyncEntry {
        SyncEntry { rel: rel.into(), is_dir: false, size, modified_ms: mtime }
    }
    fn d(rel: &str) -> SyncEntry {
        SyncEntry { rel: rel.into(), is_dir: true, size: 0, modified_ms: 0 }
    }

    #[test]
    fn empty_plans_empty() {
        let p = plan(&[], &[], SyncMode::TwoWayUpdate);
        assert!(p.is_empty());
    }

    #[test]
    fn same_entries_noop() {
        let l = vec![f("a.txt", 10, 1000), d("sub")];
        let r = vec![f("a.txt", 10, 1000 + 1500), d("sub")]; // within tolerance
        let p = plan(&l, &r, SyncMode::TwoWayUpdate);
        assert!(p.is_empty());
    }

    #[test]
    fn mirror_ltr_copies_and_deletes() {
        let l = vec![f("keep.txt", 5, 1), f("new.txt", 7, 2), f("mod.txt", 10, 100)];
        let r = vec![
            f("keep.txt", 5, 1),
            f("mod.txt", 99, 500), // newer on right, but mirror: left wins
            f("old.txt", 3, 9),
            d("gone-dir"),
        ];
        let p = plan(&l, &r, SyncMode::MirrorLeftToRight);
        let mut copies: Vec<(&str, Side)> = p.copies.iter().map(|c| (c.rel.as_str(), c.from)).collect();
        copies.sort();
        assert_eq!(copies, vec![("mod.txt", Side::Left), ("new.txt", Side::Left)]);
        assert!(p.copies.iter().all(|c| c.to == Side::Right));
        let mut dels: Vec<(&str, Side, bool)> =
            p.deletes.iter().map(|x| (x.rel.as_str(), x.side, x.is_dir)).collect();
        dels.sort();
        assert_eq!(
            dels,
            vec![("gone-dir", Side::Right, true), ("old.txt", Side::Right, false)]
        );
    }

    #[test]
    fn mirror_rtl_is_the_mirror_image() {
        let l = vec![f("old.txt", 3, 9)];
        let r = vec![f("new.txt", 7, 2)];
        let p = plan(&l, &r, SyncMode::MirrorRightToLeft);
        assert_eq!(p.copies.len(), 1);
        assert_eq!(p.copies[0].rel, "new.txt");
        assert_eq!(p.copies[0].from, Side::Right);
        assert_eq!(p.copies[0].to, Side::Left);
        assert_eq!(p.deletes.len(), 1);
        assert_eq!(p.deletes[0].rel, "old.txt");
        assert_eq!(p.deletes[0].side, Side::Left);
    }

    #[test]
    fn two_way_copies_both_directions_never_deletes() {
        let l = vec![f("only-left.txt", 1, 5), f("both.txt", 10, 100)];
        let r = vec![f("only-right.txt", 2, 6), f("both.txt", 20, 900)]; // right newer
        let p = plan(&l, &r, SyncMode::TwoWayUpdate);
        assert!(p.deletes.is_empty());
        let mut copies: Vec<(&str, Side)> = p.copies.iter().map(|c| (c.rel.as_str(), c.from)).collect();
        copies.sort();
        assert_eq!(
            copies,
            vec![
                ("both.txt", Side::Right),
                ("only-left.txt", Side::Left),
                ("only-right.txt", Side::Right),
            ]
        );
    }

    #[test]
    fn two_way_ambiguous_conflict_is_skipped() {
        // equal mtimes, differing size → conservative skip
        let l = vec![f("x.bin", 10, 500)];
        let r = vec![f("x.bin", 20, 500)];
        let p = plan(&l, &r, SyncMode::TwoWayUpdate);
        assert!(p.is_empty());
    }

    #[test]
    fn dirs_never_copied_but_deleted_in_mirror() {
        let l = vec![d("sub"), f("sub/a.txt", 1, 1)];
        let r = vec![d("sub"), f("sub/a.txt", 1, 1), d("extra"), f("extra/b.txt", 2, 2)];
        let p = plan(&l, &r, SyncMode::MirrorLeftToRight);
        assert!(p.copies.is_empty());
        // the extra/ dir delete subsumes extra/b.txt (no redundant file delete)
        let dels: Vec<(&str, bool)> = p.deletes.iter().map(|x| (x.rel.as_str(), x.is_dir)).collect();
        assert_eq!(dels, vec![("extra", true)]);
    }

    #[test]
    fn one_sided_dir_copies_as_unit() {
        // Single-level compare rows: a one-sided dir must copy as a unit
        // (executor expands recursively) — mirrors must not skip folders.
        let l = vec![d("docs")];
        let r = vec![];
        let p = plan(&l, &r, SyncMode::MirrorLeftToRight);
        assert_eq!(p.copies.len(), 1);
        assert_eq!(p.copies[0].rel, "docs");
        assert!(p.copies[0].is_dir);
        assert_eq!(p.copies[0].from, Side::Left);
        // mirror the other way: left-only dir → deleted from left
        let p2 = plan(&l, &r, SyncMode::MirrorRightToLeft);
        assert!(p2.copies.is_empty());
        assert_eq!(p2.deletes.len(), 1);
        assert!(p2.deletes[0].is_dir);
        // two-way: copied, never deleted
        let p3 = plan(&l, &r, SyncMode::TwoWayUpdate);
        assert_eq!(p3.copies.len(), 1);
        assert!(p3.copies[0].is_dir);
        assert!(p3.deletes.is_empty());
    }

    #[test]
    fn nested_paths_preserved_and_sorted() {
        let l = vec![f("z/deep.txt", 1, 1), f("a/deep.txt", 1, 1)];
        let r = vec![];
        let p = plan(&l, &r, SyncMode::MirrorLeftToRight);
        let rels: Vec<&str> = p.copies.iter().map(|c| c.rel.as_str()).collect();
        assert_eq!(rels, vec!["a/deep.txt", "z/deep.txt"]);
    }
}