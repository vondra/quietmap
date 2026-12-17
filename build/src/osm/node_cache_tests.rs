//! Tests for `node_cache`.

use super::{ENTRY_SIZE, MAX_NODE_ID, MmapWriter, NodeCache, WriteOutcome};
use crate::osm::junctions::NodeIdBitmap;
use std::fs::OpenOptions;

fn cache_from_entries(path: &std::path::Path, entries: &[(u64, f64, f64)]) -> NodeCache {
    let file_size = MAX_NODE_ID * ENTRY_SIZE;
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(true)
        .open(path)
        .unwrap();
    file.set_len(file_size).unwrap();
    let mut mmap = unsafe { memmap2::MmapMut::map_mut(&file).unwrap() };
    let present = NodeIdBitmap::new().unwrap();
    let writer = MmapWriter {
        ptr: mmap.as_mut_ptr(),
        len: mmap.len(),
    };
    for &(id, lat, lon) in entries {
        assert!(matches!(writer.write(id, lat, lon), WriteOutcome::Written));
        present.insert(id as i64);
    }
    mmap.flush().unwrap();
    NodeCache {
        mmap: mmap.make_read_only().unwrap(),
        present,
        count: entries.len() as u64,
    }
}

#[test]
fn present_zero_zero_node_is_not_treated_as_missing() {
    let directory =
        std::env::temp_dir().join(format!("osm-cache-nullisland-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    let path = directory.join("nodes.cache");
    let cache = cache_from_entries(&path, &[(1, 0.0, 0.0), (2, 50.0, 14.0)]);
    assert_eq!(cache.get(1), Some([0.0, 0.0]));
    assert_eq!(cache.get(2), Some([50.0, 14.0]));
    assert_eq!(cache.get(3), None);
    assert_eq!(cache.count(), 2);
    drop(cache);
    std::fs::remove_dir_all(directory).unwrap();
}
