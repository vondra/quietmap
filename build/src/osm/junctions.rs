//! Preserve repeated OSM linear-way node identities through geometric simplification.

use anyhow::Result;
use memmap2::{MmapMut, MmapRaw};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::osm::node_cache::MAX_NODE_ID;

pub struct NodeIdBitmap(MmapRaw);

impl NodeIdBitmap {
    pub(crate) fn new() -> Result<Self> {
        // Anonymous zero pages allocate physical memory only for touched ID ranges.
        Ok(Self(MmapRaw::from(MmapMut::map_anon(
            MAX_NODE_ID.div_ceil(64) as usize * size_of::<u64>(),
        )?)))
    }

    fn word(&self, node_id: i64) -> Option<(&AtomicU64, u64)> {
        let id = u64::try_from(node_id).ok().filter(|id| *id < MAX_NODE_ID)?;
        let offset = (id / 64) as usize * size_of::<u64>();
        // SAFETY: mmap is writable and page-aligned, offset is in bounds and
        // u64-aligned. MmapRaw never creates shared byte slices; every memory
        // access is atomic. The map outlives all borrowed atomics and workers.
        let word = unsafe { AtomicU64::from_ptr(self.0.as_mut_ptr().add(offset).cast::<u64>()) };
        Some((word, 1 << (id % 64)))
    }

    pub(crate) fn insert(&self, node_id: i64) -> bool {
        self.word(node_id)
            .is_some_and(|(word, mask)| word.fetch_or(mask, Ordering::Relaxed) & mask == 0)
    }

    pub fn contains(&self, node_id: i64) -> bool {
        self.word(node_id)
            .is_some_and(|(word, mask)| word.load(Ordering::Relaxed) & mask != 0)
    }
}

/// Unique node-id set shared across Pass 0 workers (selected-layer cache filter).
pub struct NodeIdSet {
    bits: NodeIdBitmap,
    count: AtomicU64,
}

impl NodeIdSet {
    pub fn new() -> Result<Self> {
        Ok(Self {
            bits: NodeIdBitmap::new()?,
            count: AtomicU64::new(0),
        })
    }

    pub fn insert(&self, node_id: i64) {
        if self.bits.insert(node_id) {
            self.count.fetch_add(1, Ordering::Relaxed);
        }
    }

    pub fn count(&self) -> u64 {
        self.count.load(Ordering::Relaxed)
    }

    pub fn finish(self) -> NodeIdBitmap {
        self.bits
    }
}

pub struct JunctionCensus {
    seen: NodeIdBitmap,
    repeated: NodeIdBitmap,
    count: AtomicU64,
}

impl JunctionCensus {
    pub fn new() -> Result<Self> {
        Ok(Self {
            seen: NodeIdBitmap::new()?,
            repeated: NodeIdBitmap::new()?,
            count: AtomicU64::new(0),
        })
    }

    pub fn record(&self, node_id: i64) {
        if !self.seen.insert(node_id) && self.repeated.insert(node_id) {
            self.count.fetch_add(1, Ordering::Relaxed);
        }
    }

    /// Mark a node a junction outright: control points must survive
    /// simplification whether or not any way references them twice.
    pub fn preserve(&self, node_id: i64) {
        self.seen.insert(node_id);
        if self.repeated.insert(node_id) {
            self.count.fetch_add(1, Ordering::Relaxed);
        }
    }

    pub fn count(&self) -> u64 {
        self.count.load(Ordering::Relaxed)
    }

    pub fn finish(self) -> NodeIdBitmap {
        self.repeated
    }
}

#[cfg(test)]
#[path = "junctions_tests.rs"]
mod tests;
