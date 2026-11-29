//! Ring-file reuse for exterior-anchored buildings, parallel ring parsing into the scene and
//! thread-safe pre-parsed display record / pass-rate cache across rings.

use crate::aircraft::rolls::{HeardPath, prepare as prepare_rolls};
use crate::aircraft::{RingTile, reads_fine_boxes};
use crate::answer::display_fields_of;
use crate::candidates::DisplayRef;
use crate::obstacles::Scene;
use crate::percentiles::{Group, Passes};
use crate::release::{Release, RingFiles};
use crate::scene::Ground;
use physics::doc29::atmosphere::PlaceAtmosphere;
use rayon::prelude::*;
use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::sync::Mutex;
use tiles::aircraft::Aircraft;
use tiles::geo::{LocalFrame, TileId};
use tiles::sources::{Layer, Sources};
use tiles::terrain::Terrain;
use tiles::{Kind, obstacles::Obstacles};

/// Parsed sources and aircraft tiles of one ring.
pub(crate) type ParsedRing<'a> = (Vec<(usize, TileId, Sources<'a>)>, Vec<RingTile<'a>>);

/// True when `anchor_centre` and `anchor_frame` request the exact same ring-1 tile set and fine
/// aircraft boxes as `click_centre` and `click_frame`, allowing ring-1 buffers and the obstacle
/// scene to be reused directly with `Scene::reframe`.
pub(crate) fn ring1_matches_anchor(
    click_frame: &LocalFrame,
    click_centre: TileId,
    anchor_frame: &LocalFrame,
    anchor_centre: TileId,
) -> bool {
    if click_centre != anchor_centre {
        return false;
    }
    let tiles = [anchor_centre.ring(0), anchor_centre.ring(1)].concat();
    tiles
        .into_iter()
        .all(|tile| reads_fine_boxes(click_frame, tile) == reads_fine_boxes(anchor_frame, tile))
}

/// Parses ring-1 obstacle tiles in parallel into a new `Scene`.
pub(crate) fn parse_ring1_obstacles<'a>(
    frame: LocalFrame,
    read: &'a RingFiles,
) -> Result<Scene<'a>, String> {
    let parsed: Vec<Result<(TileId, Option<Obstacles<'a>>), String>> = (0..read.tiles.len())
        .into_par_iter()
        .map(|idx| {
            let obs = read
                .file(idx, Kind::Obstacles)
                .map(Obstacles::parse)
                .transpose()
                .map_err(|e| e.to_string())?;
            Ok((read.tiles[idx], obs))
        })
        .collect();
    let mut ring_obs = Vec::with_capacity(parsed.len());
    for entry in parsed {
        ring_obs.push(entry?);
    }
    let mut scene = Scene::new(frame);
    scene.insert_all(ring_obs);
    Ok(scene)
}

/// Builds ring 1 around `anchor_centre`, reusing already-read files from `click_ring1` whose kind
/// was requested identically in both frames.
pub(crate) fn anchor_ring1(
    release: &Release,
    click_frame: &LocalFrame,
    click_ring1: &RingFiles,
    anchor_frame: &LocalFrame,
    anchor_centre: TileId,
) -> Result<(RingFiles, usize, u64, f64), String> {
    let tiles = [anchor_centre.ring(0), anchor_centre.ring(1)].concat();
    let kinds = vec![
        Kind::Terrain,
        Kind::Obstacles,
        Kind::Sources,
        Kind::Aircraft,
        Kind::AircraftFar,
        Kind::AircraftRolls,
    ];
    let want_anchor = |tile: TileId, kind: Kind| match kind {
        Kind::Aircraft => reads_fine_boxes(anchor_frame, tile),
        Kind::AircraftFar => !reads_fine_boxes(anchor_frame, tile),
        _ => true,
    };
    let had_in_click = |tile: TileId, kind: Kind| -> Option<Option<&[u8]>> {
        let idx = click_ring1.tiles.iter().position(|&t| t == tile)?;
        let click_wanted = match kind {
            Kind::Aircraft => reads_fine_boxes(click_frame, tile),
            Kind::AircraftFar => !reads_fine_boxes(click_frame, tile),
            _ => true,
        };
        click_wanted.then(|| click_ring1.file(idx, kind))
    };
    let mut missing = Vec::new();
    for &tile in &tiles {
        for &kind in &kinds {
            if want_anchor(tile, kind) && had_in_click(tile, kind).is_none() {
                missing.push((tile, kind));
            }
        }
    }
    let started = std::time::Instant::now();
    let fetched = if missing.is_empty() {
        Vec::new()
    } else {
        tiles::square::read_tiles(&release.year_root, &missing)?
    };
    let extra_seconds = started.elapsed().as_secs_f64();
    let mut fetched_iter = fetched.into_iter();
    let (mut extra_reads, mut extra_bytes) = (0usize, 0u64);
    let mut files = Vec::with_capacity(tiles.len() * kinds.len());
    for &tile in &tiles {
        for &kind in &kinds {
            if !want_anchor(tile, kind) {
                files.push(None);
            } else if let Some(existing) = had_in_click(tile, kind) {
                files.push(existing.map(|b| b.to_vec()));
            } else {
                let bytes = fetched_iter.next().expect("one read per missing tile");
                if let Some(b) = &bytes {
                    extra_reads += 1;
                    extra_bytes += b.len() as u64;
                }
                files.push(bytes);
            }
        }
    }
    let total_bytes = files.iter().flatten().map(|f| f.len() as u64).sum();
    let total_count = files.iter().filter(|f| f.is_some()).count();
    Ok((
        RingFiles {
            tiles,
            kinds,
            files,
            bytes: total_bytes,
            tile_count: total_count,
            read_seconds: extra_seconds,
        },
        extra_reads,
        extra_bytes,
        extra_seconds,
    ))
}

/// Parses one ring's tiles in parallel into `ground`, `obstacles` (when `parse_obstacles` is true),
/// `rolls_read` and returns its sources and aircraft tiles.
#[allow(clippy::too_many_arguments)]
pub(crate) fn parse_ring_into_scene<'a>(
    release: &Release,
    read: &'a RingFiles,
    reads_terrain: bool,
    parse_obstacles: bool,
    ground: &mut Ground,
    obstacles: &mut Scene<'a>,
    roll_atmospheres: &mut HashMap<tiles::square::Square, PlaceAtmosphere>,
    rolls_read: &mut Vec<HeardPath>,
) -> Result<ParsedRing<'a>, String> {
    type Parsed<'a> = (
        Option<Terrain>,
        Option<Obstacles<'a>>,
        Option<Sources<'a>>,
        [Option<Aircraft<'a>>; 2],
        Option<Vec<tiles::aircraft_rolls::Roll>>,
    );
    let parsed: Vec<Result<Parsed<'a>, String>> = (0..read.tiles.len())
        .into_par_iter()
        .map(|index| {
            let terrain = if reads_terrain {
                read.file(index, Kind::Terrain)
                    .map(Terrain::parse)
                    .transpose()
            } else {
                Ok(None)
            };
            let tile_obs = if parse_obstacles {
                read.file(index, Kind::Obstacles)
                    .map(Obstacles::parse)
                    .transpose()
            } else {
                Ok(None)
            };
            let sources = read
                .file(index, Kind::Sources)
                .map(Sources::parse)
                .transpose();
            let [fine, far] = [Kind::Aircraft, Kind::AircraftFar].map(|kind| {
                read.file(index, kind)
                    .map(Aircraft::parse)
                    .transpose()
                    .map_err(|e| e.to_string())
            });
            let rolls = read
                .file(index, Kind::AircraftRolls)
                .map(tiles::aircraft_rolls::parse)
                .transpose();
            Ok((
                terrain.map_err(|e| e.to_string())?,
                tile_obs.map_err(|e| e.to_string())?,
                sources.map_err(|e| e.to_string())?,
                [fine?, far?],
                rolls.map_err(|e| e.to_string())?,
            ))
        })
        .collect();
    let (mut ring_sources, mut ring_obstacles, mut ring_aircraft) =
        (Vec::new(), Vec::new(), Vec::new());
    for (index, (&tile, parsed)) in read.tiles.iter().zip(parsed).enumerate() {
        let (terrain, tile_obstacles, sources, [fine, far], rolls) = parsed?;
        if reads_terrain {
            ground.insert(tile, terrain);
        }
        if parse_obstacles {
            ring_obstacles.push((tile, tile_obstacles));
        }
        if let Some(sources) = sources {
            ring_sources.push((index, tile, sources));
        }
        if let Some(heard) = fine.or(far) {
            ring_aircraft.push(RingTile { tile, heard });
        }
        if let Some(rolls) = rolls {
            let square = tiles::square::Square::of(tile);
            let place = match roll_atmospheres.entry(square) {
                Entry::Occupied(known) => known.into_mut(),
                Entry::Vacant(slot) => {
                    let (lat, lon) = square.middle_tile().centre().to_degrees();
                    let weather = physics::weather::read_place(&release.weather_path, lat, lon)?;
                    slot.insert(PlaceAtmosphere::new(&weather.alpha_db_per_km))
                }
            };
            rolls_read.extend(prepare_rolls(tile, &rolls, place));
        }
    }
    if parse_obstacles {
        obstacles.insert_all(ring_obstacles);
    }
    Ok((ring_sources, ring_aircraft))
}

/// Thread-safe persistent cache of decoded display records and parsed pass rates across rings.
/// Stores each ring's already-parsed `Sources` once so updates and row line attachment never
/// re-parse tile headers.
pub(crate) struct DisplayCache<'a> {
    parsed: Vec<Vec<Option<(TileId, Sources<'a>)>>>,
    records: Mutex<HashMap<(DisplayRef, Layer), serde_json::Value>>,
    passes: Mutex<HashMap<(DisplayRef, Layer), Passes>>,
}

impl<'a> DisplayCache<'a> {
    pub fn empty(ring_capacity: usize) -> Self {
        Self {
            parsed: (0..ring_capacity).map(|_| Vec::new()).collect(),
            records: Mutex::new(HashMap::new()),
            passes: Mutex::new(HashMap::new()),
        }
    }

    pub fn set_ring(
        &mut self,
        ring: usize,
        tile_count: usize,
        sources: Vec<(usize, TileId, Sources<'a>)>,
    ) {
        if ring >= self.parsed.len() {
            self.parsed.resize_with(ring + 1, Vec::new);
        }
        let mut slots: Vec<Option<(TileId, Sources<'a>)>> = (0..tile_count).map(|_| None).collect();
        for (idx, tile, src) in sources {
            slots[idx] = Some((tile, src));
        }
        self.parsed[ring] = slots;
    }

    /// Returns every already-parsed `(TileId, &Sources)` held across all loaded rings.
    pub fn parsed_tiles(&self) -> Vec<(TileId, &Sources<'a>)> {
        self.parsed
            .iter()
            .flat_map(|ring| {
                ring.iter()
                    .filter_map(|slot| slot.as_ref().map(|(tile, src)| (*tile, src)))
            })
            .collect()
    }

    pub fn record(&self, display: DisplayRef, layer: Layer) -> Result<serde_json::Value, String> {
        if let Some(cached) = self.records.lock().unwrap().get(&(display, layer)) {
            return Ok(cached.clone());
        }
        let (_, sources) = self
            .parsed
            .get(usize::from(display.ring))
            .and_then(|ring| ring.get(usize::from(display.tile)))
            .and_then(Option::as_ref)
            .ok_or("display of an unread or absent sources tile")?;
        let value = display_fields_of(sources, display.attribute, layer)?;
        self.records
            .lock()
            .unwrap()
            .insert((display, layer), value.clone());
        Ok(value)
    }

    pub fn passes(&self, group: &Group) -> Result<Passes, String> {
        let key = (group.display, group.layer);
        if let Some(&cached) = self.passes.lock().unwrap().get(&key) {
            return Ok(cached);
        }
        let record = self.record(group.display, group.layer)?;
        let parsed = Passes::read(group.layer, &record);
        self.passes.lock().unwrap().insert(key, parsed);
        Ok(parsed)
    }
}
