//! Synchronous read-only PMTiles v3 tile lookup from a local archive file.

use flate2::read::GzDecoder;
use std::fs::File;
use std::io::Read;
use std::os::unix::fs::FileExt;
use std::path::Path;

const HEADER_SIZE: usize = 127;
const MAGIC: &[u8; 7] = b"PMTiles";
const MAX_LEAF_DEPTH: usize = 4;
/// Upper limit on a single PMTiles directory after decompression (guards against gzip bombs).
const MAX_DIRECTORY_BYTES: usize = 64 * 1024 * 1024;
/// Upper limit on a single encoded tile read (a 512x512 HM3/HMD tile is ~64 KiB).
const MAX_TILE_BYTES: usize = 16 * 1024 * 1024;
/// Minimum encoded size (bytes) of one PMTiles v3 directory entry (4 varints).
const MIN_ENTRY_BYTES: usize = 4;

/// Number of tiles in all zoom levels strictly below `z`.
const PYRAMID_SIZE_BY_ZOOM: [u64; 32] = [
    0,
    1,
    5,
    21,
    85,
    341,
    1_365,
    5_461,
    21_845,
    87_381,
    349_525,
    1_398_101,
    5_592_405,
    22_369_621,
    89_478_485,
    357_913_941,
    1_431_655_765,
    5_726_623_061,
    22_906_492_245,
    91_625_968_981,
    366_503_875_925,
    1_466_015_503_701,
    5_864_062_014_805,
    23_456_248_059_221,
    93_824_992_236_885,
    375_299_968_947_541,
    1_501_199_875_790_165,
    6_004_799_503_160_661,
    24_019_198_012_642_645,
    96_076_792_050_570_581,
    384_307_168_202_282_325,
    1_537_228_672_809_129_301,
];

#[derive(Clone, Copy, Debug)]
struct DirEntry {
    tile_id: u64,
    offset: u64,
    length: u32,
    run_length: u32,
}

/// An opened local PMTiles v3 archive with its parsed root directory.
pub struct PmTilesArchive {
    /// The deepest zoom the archive holds: the zoom a heatmap's archive was painted at.
    pub max_zoom: u8,
    file: File,
    file_len: u64,
    leaf_offset: u64,
    data_offset: u64,
    internal_compression: u8,
    root: Vec<DirEntry>,
}

impl PmTilesArchive {
    pub fn open(path: &Path) -> Result<Self, String> {
        let file = File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let file_len = file
            .metadata()
            .map_err(|e| format!("{}: {e}", path.display()))?
            .len();
        if file_len < HEADER_SIZE as u64 {
            return Err(format!("{}: truncated PMTiles header", path.display()));
        }
        let mut header = [0u8; HEADER_SIZE];
        file.read_exact_at(&mut header, 0)
            .map_err(|e| format!("{}: {e}", path.display()))?;
        if &header[..7] != MAGIC || header[7] != 3 {
            return Err(format!("{}: not a PMTiles v3 archive", path.display()));
        }
        let u64_at = |offset: usize| {
            u64::from_le_bytes(header[offset..offset + 8].try_into().expect("8 bytes"))
        };
        let root_offset = u64_at(8);
        let root_length = u64_at(16);
        let leaf_offset = u64_at(40);
        let data_offset = u64_at(56);
        let internal_compression = header[97];
        let root = read_directory(
            &file,
            file_len,
            root_offset,
            root_length,
            internal_compression,
        )
        .map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(Self {
            max_zoom: header[101],
            file,
            file_len,
            leaf_offset,
            data_offset,
            internal_compression,
            root,
        })
    }

    /// Reads the raw stored bytes of tile `(z, x, y)`, or `Ok(None)` when absent from the archive.
    pub fn read_tile(&self, z: u8, x: u32, y: u32) -> Result<Option<Vec<u8>>, String> {
        let tile_id = zxy_to_tile_id(z, x, y)?;
        let mut dir = &self.root;
        let mut owned: Vec<DirEntry>;
        for _ in 0..MAX_LEAF_DEPTH {
            let Some(entry) = find_entry(dir, tile_id) else {
                return Ok(None);
            };
            if entry.run_length == 0 {
                let offset = self
                    .leaf_offset
                    .checked_add(entry.offset)
                    .ok_or("PMTiles leaf directory offset overflow")?;
                owned = read_directory(
                    &self.file,
                    self.file_len,
                    offset,
                    u64::from(entry.length),
                    self.internal_compression,
                )?;
                dir = &owned;
                continue;
            }
            let offset = self
                .data_offset
                .checked_add(entry.offset)
                .ok_or("PMTiles tile offset overflow")?;
            let length = check_range(self.file_len, offset, u64::from(entry.length), "tile")?;
            if length > MAX_TILE_BYTES {
                return Err("PMTiles tile exceeds size limit".into());
            }
            let mut bytes = vec![0u8; length];
            self.file
                .read_exact_at(&mut bytes, offset)
                .map_err(|e| e.to_string())?;
            return Ok(Some(bytes));
        }
        Err("PMTiles leaf directory depth exceeded".into())
    }
}

/// Checks that `[offset, offset + length)` fits inside `file_len` before allocating a buffer.
fn check_range(file_len: u64, offset: u64, length: u64, label: &str) -> Result<usize, String> {
    let end = offset
        .checked_add(length)
        .ok_or_else(|| format!("PMTiles {label} range overflow"))?;
    if end > file_len {
        return Err(format!("PMTiles {label} exceeds archive size"));
    }
    usize::try_from(length).map_err(|_| format!("PMTiles {label} too large"))
}

/// Converts `(z, x, y)` to a PMTiles v3 Hilbert tile ID.
pub fn zxy_to_tile_id(z: u8, x: u32, y: u32) -> Result<u64, String> {
    if usize::from(z) >= PYRAMID_SIZE_BY_ZOOM.len() || x >= (1u32 << z) || y >= (1u32 << z) {
        return Err(format!("invalid tile coordinate {z}/{x}/{y}"));
    }
    if z == 0 {
        return Ok(0);
    }
    let n = 1u64 << z;
    let mask = (n - 1) as u32;
    let (mut hx, mut hy) = (x, y);
    let mut d = 0u64;
    let mut s = n >> 1;
    while s > 0 {
        let rx = u64::from((u64::from(hx) & s) != 0);
        let ry = u64::from((u64::from(hy) & s) != 0);
        d += s * s * ((3 * rx) ^ ry);
        if ry == 0 {
            if rx == 1 {
                hx ^= mask;
                hy ^= mask;
            }
            std::mem::swap(&mut hx, &mut hy);
        }
        s >>= 1;
    }
    Ok(PYRAMID_SIZE_BY_ZOOM[usize::from(z)] + d)
}

fn find_entry(entries: &[DirEntry], tile_id: u64) -> Option<DirEntry> {
    match entries.binary_search_by_key(&tile_id, |entry| entry.tile_id) {
        Ok(index) => Some(entries[index]),
        Err(next) if next > 0 => {
            let prev = entries[next - 1];
            if prev.run_length == 0 || tile_id - prev.tile_id < u64::from(prev.run_length) {
                Some(prev)
            } else {
                None
            }
        }
        Err(_) => None,
    }
}

fn read_directory(
    file: &File,
    file_len: u64,
    offset: u64,
    length: u64,
    compression: u8,
) -> Result<Vec<DirEntry>, String> {
    let raw_len = check_range(file_len, offset, length, "directory")?;
    if raw_len > MAX_DIRECTORY_BYTES {
        return Err("PMTiles directory exceeds size limit".into());
    }
    let mut raw = vec![0u8; raw_len];
    file.read_exact_at(&mut raw, offset)
        .map_err(|e| e.to_string())?;
    let bytes = match compression {
        1 => raw,
        2 => {
            let mut decoded = Vec::new();
            GzDecoder::new(raw.as_slice())
                .take((MAX_DIRECTORY_BYTES + 1) as u64)
                .read_to_end(&mut decoded)
                .map_err(|e| e.to_string())?;
            if decoded.len() > MAX_DIRECTORY_BYTES {
                return Err("decompressed PMTiles directory exceeds size limit".into());
            }
            decoded
        }
        other => return Err(format!("unsupported PMTiles directory compression {other}")),
    };
    parse_directory(&bytes)
}

fn read_varint(bytes: &[u8], cursor: &mut usize) -> Result<u64, String> {
    let mut value = 0u64;
    let mut shift = 0u32;
    while *cursor < bytes.len() {
        let byte = bytes[*cursor];
        *cursor += 1;
        value |= u64::from(byte & 0x7f) << shift;
        if byte & 0x80 == 0 {
            return Ok(value);
        }
        shift += 7;
        if shift >= 64 {
            return Err("invalid PMTiles varint".into());
        }
    }
    Err("truncated PMTiles directory".into())
}

fn parse_directory(bytes: &[u8]) -> Result<Vec<DirEntry>, String> {
    let mut cursor = 0;
    let count = usize::try_from(read_varint(bytes, &mut cursor)?).map_err(|_| "directory size")?;
    let remaining = bytes.len().saturating_sub(cursor);
    if count > remaining / MIN_ENTRY_BYTES {
        return Err("PMTiles directory entry count exceeds buffer".into());
    }
    let mut entries = vec![
        DirEntry {
            tile_id: 0,
            offset: 0,
            length: 0,
            run_length: 0,
        };
        count
    ];
    let mut last_id = 0u64;
    for entry in &mut entries {
        last_id = last_id
            .checked_add(read_varint(bytes, &mut cursor)?)
            .ok_or("PMTiles tile_id overflow")?;
        entry.tile_id = last_id;
    }
    for entry in &mut entries {
        entry.run_length =
            u32::try_from(read_varint(bytes, &mut cursor)?).map_err(|_| "run_length overflow")?;
    }
    for entry in &mut entries {
        entry.length =
            u32::try_from(read_varint(bytes, &mut cursor)?).map_err(|_| "length overflow")?;
    }
    for i in 0..entries.len() {
        let raw_offset = read_varint(bytes, &mut cursor)?;
        entries[i].offset = if raw_offset == 0 {
            if i == 0 {
                return Err("first PMTiles entry has relative offset".into());
            }
            entries[i - 1]
                .offset
                .checked_add(u64::from(entries[i - 1].length))
                .ok_or("PMTiles relative offset overflow")?
        } else {
            raw_offset - 1
        };
    }
    Ok(entries)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zxy_to_tile_id_matches_pmtiles_v3_vectors() {
        assert_eq!(zxy_to_tile_id(0, 0, 0).unwrap(), 0);
        assert_eq!(zxy_to_tile_id(1, 1, 0).unwrap(), 4);
        assert_eq!(zxy_to_tile_id(2, 1, 3).unwrap(), 11);
        assert_eq!(zxy_to_tile_id(3, 3, 0).unwrap(), 26);
        assert_eq!(zxy_to_tile_id(20, 0, 0).unwrap(), 366_503_875_925);
        assert_eq!(zxy_to_tile_id(31, 0, 0).unwrap(), 1_537_228_672_809_129_301);
        let max_v = (1u32 << 31) - 1;
        assert_eq!(
            zxy_to_tile_id(31, max_v, max_v).unwrap(),
            4_611_686_018_427_387_903
        );
        assert_eq!(
            zxy_to_tile_id(31, 0, max_v).unwrap(),
            3_074_457_345_618_258_602
        );
        assert_eq!(
            zxy_to_tile_id(31, max_v, 0).unwrap(),
            6_148_914_691_236_517_204
        );
    }

    #[test]
    fn rejects_declared_lengths_and_entry_counts_exceeding_file() {
        // Directory claiming 1,000,000,000 entries inside 6 bytes must be rejected before allocating.
        let mut bogus_dir = Vec::new();
        let mut count = 1_000_000_000u64;
        loop {
            let mut b = (count & 0x7f) as u8;
            count >>= 7;
            if count != 0 {
                b |= 0x80;
            }
            bogus_dir.push(b);
            if count == 0 {
                break;
            }
        }
        let err = parse_directory(&bogus_dir).unwrap_err();
        assert!(err.contains("exceeds buffer"), "unexpected error: {err}");

        // Header whose root directory length exceeds the 127-byte file must fail before allocating.
        let path =
            std::env::temp_dir().join(format!("qm-pmtiles-bounds-{}.pmtiles", std::process::id()));
        let mut header = [0u8; HEADER_SIZE];
        header[..7].copy_from_slice(MAGIC);
        header[7] = 3;
        header[8..16].copy_from_slice(&127u64.to_le_bytes());
        header[16..24].copy_from_slice(&(1u64 << 40).to_le_bytes());
        header[97] = 1;
        std::fs::write(&path, header).unwrap();
        let open_err = PmTilesArchive::open(&path).err().expect("must fail");
        assert!(
            open_err.contains("exceeds archive size"),
            "unexpected open error: {open_err}"
        );

        // Archive with a valid 1-entry root directory whose tile length exceeds file size.
        // Entry: count=1, tile_id_delta=0, run_length=1, length=1_000_000_000 (varint), offset=1 (0).
        let dir = [1u8, 0, 1, 0x80, 0x94, 0xeb, 0xdc, 0x03, 1];
        let mut file = vec![0u8; HEADER_SIZE + dir.len()];
        file[..7].copy_from_slice(MAGIC);
        file[7] = 3;
        file[8..16].copy_from_slice(&127u64.to_le_bytes());
        file[16..24].copy_from_slice(&(dir.len() as u64).to_le_bytes());
        file[56..64].copy_from_slice(&((HEADER_SIZE + dir.len()) as u64).to_le_bytes());
        file[97] = 1;
        file[HEADER_SIZE..].copy_from_slice(&dir);
        std::fs::write(&path, file).unwrap();
        let archive = PmTilesArchive::open(&path).unwrap();
        let tile_err = archive.read_tile(0, 0, 0).unwrap_err();
        assert!(
            tile_err.contains("exceeds archive size"),
            "unexpected tile error: {tile_err}"
        );

        // Archive large enough to hold an oversized tile (> MAX_TILE_BYTES) must still reject
        // before allocating.
        let oversize = (MAX_TILE_BYTES + 1) as u64;
        let mut dir2 = vec![1u8, 0, 1];
        let mut v = oversize;
        loop {
            let mut b = (v & 0x7f) as u8;
            v >>= 7;
            if v != 0 {
                b |= 0x80;
            }
            dir2.push(b);
            if v == 0 {
                break;
            }
        }
        dir2.push(1);
        let mut file2 = vec![0u8; HEADER_SIZE + dir2.len()];
        file2[..7].copy_from_slice(MAGIC);
        file2[7] = 3;
        file2[8..16].copy_from_slice(&127u64.to_le_bytes());
        file2[16..24].copy_from_slice(&(dir2.len() as u64).to_le_bytes());
        file2[56..64].copy_from_slice(&((HEADER_SIZE + dir2.len()) as u64).to_le_bytes());
        file2[97] = 1;
        file2[HEADER_SIZE..].copy_from_slice(&dir2);
        std::fs::write(&path, &file2).unwrap();
        let f = std::fs::OpenOptions::new().write(true).open(&path).unwrap();
        f.set_len((HEADER_SIZE + dir2.len()) as u64 + oversize)
            .unwrap();
        drop(f);
        let archive2 = PmTilesArchive::open(&path).unwrap();
        let cap_err = archive2.read_tile(0, 0, 0).unwrap_err();
        assert!(
            cap_err.contains("exceeds size limit"),
            "unexpected tile cap error: {cap_err}"
        );
        let _ = std::fs::remove_file(path);
    }
}
