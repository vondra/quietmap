// The streamed popup contract of `/api/popup`: every line is one PopupUpdate (the whole answer so
// far, replacing the previous line) or one PopupError. Levels are dB rounded to 0.1; `null` is
// silence (no modelled source reaches the point in that period).

export type Level = number | null

/** Day (07-19), evening (19-23), night (23-07) and the day-evening-night level. */
export interface PeriodLevels {
  ld: Level
  le: Level
  ln: Level
  lden: Level
}

/** The kinds of the aircraft layer: Doc 29's engine installations, helicopters, and the airport's
 *  taxiing and take-off rolls. */
export type AircraftKind = 'airliners' | 'regional_business_jets' | 'propeller' | 'helicopters' | 'ground'

/** What flies over the point: per band of maximum level (dB, at or above) the flights of an
 *  average day and those at night (23-07), their mean height above the ground there and the type
 *  flying most of them (null without flights); the helicopters a day above the lowest band. Each
 *  flight of the year counts once, at its loudest moment, outdoors in the open. */
export interface AircraftEvents {
  above_db: number[]
  per_day: number[]
  night: number[]
  height_m: (number | null)[]
  type: (string | null)[]
  helicopters_per_day: number
}

/** One layer's levels at the point. */
export interface LayerLevels extends PeriodLevels {
  source_type: string
  /** The aircraft layer alone, its flights and its airports' ground operations: its Nden in sone
   *  (the final update's). */
  nden_sone?: number
  /** The aircraft layer's share of the place's loudness, a fraction (the final update's). */
  share?: number
  /** What the popup leaves out of a ground layer: its levels, and how many contributors they are. */
  unlisted?: PeriodLevels
  unlisted_sources?: number
  /** What the aircraft layer is made of: each kind's share of its Lden energy, those of 0.5 % or
   *  more (the final update's). */
  kinds?: Partial<Record<AircraftKind, number>>
  /** What flies over the point (the aircraft layer, from the first update on). */
  events?: AircraftEvents
  /** Lden if everything the stop rule left out (so far) were as loud as its bound. */
  lden_upper: Level
  /** Sources computed in full, of the candidates the rings read so far. */
  evaluated: number
  candidates: number
}

/** A contributor's display record: the flat display fields of its layer, as the tile builder
 *  wrote them. Layers and fields keep being added, so every field is read defensively. */
export type ContributorMetadata = Record<string, unknown>

/** How a contributor's sound reaches the point, summed over its rays (Lden): its level over the
 *  distance with nothing in the way (the façades apart), what the air takes (dB), the screening, the
 *  ground and the tree crowns in calm air and bent down by the weather, the façades' reflection, the
 *  level here in either state, and the percent of the day, evening and night the weather bends it
 *  down. */
export interface SourcePath {
  free_lden: number | null
  air_db: number | null
  screening_db: [number | null, number | null]
  ground_db: [number | null, number | null]
  foliage_db: [number | null, number | null]
  facades_db: number
  lden: [number | null, number | null]
  bent_percent: [number | null, number | null, number | null]
}

/** One part of a row whose object has several sources (a bar's guests and its building): its
 *  display record, what it delivers and its share of the place's loudness. */
export interface ContributorPart {
  id: string
  source_type: string
  metadata: ContributorMetadata | null
  received: PeriodLevels
  share?: number
}

/** One contributor: sources sharing a name and class (a street, a railway line, a site). */
export interface Contributor {
  /** Stable across the streamed updates of one click. */
  id: string
  source_type: string
  /** Name, else reference, else class. */
  name: string
  /** Road class; null for the other layers. */
  subtype: string | null
  distance_m: number
  received_lden: Level
  received: PeriodLevels
  /** It alone: its Nden in sone (the final update's), shown when its row opens. */
  nden_sone?: number
  /** Its share of the place's loudness, a fraction (the final update's): every moment's loudness
   *  shared by the sources' energy then, so the rows add up to the whole; the list ranks by it. */
  share?: number
  path?: SourcePath
  /** Its parts when its object has several sources, the loudest alone first. */
  parts?: ContributorPart[]
  metadata: ContributorMetadata | null
  /** What the map draws of it, lines of [lat, lon] (one point for a point source): all of it within
   *  the reach in the final update, its loudest pieces before. */
  geometry?: [number, number][][]
  /** How it is heard (final update; none for a steady source): its passes per hour by day,
   *  evening and night, and whether at its distance they run together into a steady sound. */
  heard?: { per_hour: { day: number; evening: number; night: number }; steady: boolean }
}

/** One façade receiver of a building, e.g. the wall where an opened row's segments are evaluated. */
export interface FacadeReceiver {
  /** The façade's outward direction, degrees clockwise from north. */
  bearing_deg: number
  /** Canonical index among the building's exposed receivers. */
  index: number
  /** [lat, lon] 0.1 m in front of the wall. */
  receiver: [number, number]
}

/** A façade receiver with its own levels: a building's most or least exposed. */
export interface ExposedFacade extends FacadeReceiver {
  total_lden: Level
  total: PeriodLevels
}

/** A click inside a building answers as the wall-length-weighted mean of every exposed façade
 *  receiver. */
export interface BuildingAnswer {
  id: string
  height_m: number
  /** Exposed façade receivers averaged (0 when the building has no exposed façade). */
  facade_receivers: number
  /** The receivers of the highest and the lowest Lden (the final update's, when the building has
   *  an exposed façade): the END assesses a dwelling at its most exposed façade. */
  most_exposed?: ExposedFacade
  least_exposed?: ExposedFacade
  [field: string]: unknown
}

/** Outdoor noise within `radius_m` (200 m), weighted linearly across 10 m rings from the clicked
 *  point or the building's boundary, with indoor cells masked out. */
export interface PopupSurroundings {
  radius_m: number
  nden_sone: number | null
  lden: Level
}

/** A line of a flight's track: its points as [lat, lon]. */
export type TrackLine = [number, number][]

/** One of the loudest flights at the point: an ADS-B flight of the aircraft layer. */
export interface TopFlight {
  /** ICAO 24-bit address, six lowercase hex digits. */
  icao: string
  /** ATC callsign; empty when the flight sent none. */
  callsign: string
  /** ICAO type designator ("A320"); empty when unknown. */
  type: string
  /** The flight's start, Unix seconds UTC. */
  start_unix: number
  /** The period the flight passed the point in. */
  period: 'day' | 'evening' | 'night'
  /** Sound exposure level at the point of the parts of the flight the popup computed. */
  sel_db: number
  /** The flight's peak level (LAmax) at the point: the loudest of its parts, each at its closest point;
   *  the list's order. */
  lmax_db: number
  /** Horizontal distance to where that peak is reached (the closest point of the loudest part). */
  closest_m: number
  /** Height of that point above the receiver. */
  altitude_m: number
  /** The flight's line within 20 km of the point, along the flight (more than one where it leaves
   *  the area and comes back); the final answer's only. */
  track: TrackLine[]
}

/** The levels exceeded 5, 10, 50 and 90 % of the time, per period (null where silent). */
export interface PopupPercentiles {
  l5: { day: number | null; evening: number | null; night: number | null }
  l10: { day: number | null; evening: number | null; night: number | null }
  l50: { day: number | null; evening: number | null; night: number | null }
  l90: { day: number | null; evening: number | null; night: number | null }
}

/** How loud the place sounds: Zwicker's loudness (ISO 532-1, sone: twice the sone, twice as loud)
 *  of every moment, averaged over each period as it sounds and over the whole day as Nden (the
 *  evening counted 5 dB and the night 10 dB louder, as Lden counts them, the periods by their
 *  hours). */
export interface PopupLoudness {
  mean_sone: { day: number | null; evening: number | null; night: number | null }
  nden_sone: number | null
}

/** What the click read and computed so far. */
export interface PopupStats {
  rings: number
  reads: number
  bytes: number
  read_ms: number
  candidate_ms: number
  evaluate_ms: number
  elapsed_ms: number
}

/** Where a listed piece's nearest ray runs: the receiver's altitude (m) and the ray on the map,
 *  [lat, lon] of the piece's closest point, then of the receiver. */
export interface PieceTrace {
  receiver_altitude_m: number
  ray?: [[number, number], [number, number]]
}

/** What one ray of a piece's own run (`piece=`) was computed over: the ground under it from the
 *  source (distance m, altitude m, G: 1 soft, 0 hard), the source's altitude, and the walls the
 *  computation looked at: distance from the source (m), height above the ground (m), a building's
 *  (true) or a barrier's (false). The receiver's altitude is the piece's trace's. */
export interface RayProfile {
  ground: [number, number, number][]
  source_altitude_m: number
  walls: [number, number, boolean][]
}

/** An opened row's segments on the map (`source`, the row's id): each listed piece in the colour
 *  of its line in the list (the selected one marked), every ray the selected piece was summed over
 *  in the colour of what it delivers (the selected ray marked), and the point the level is computed
 *  at. */
export interface SegmentFan {
  /** A new visitor selection asks the map to frame it; a restored link does not. */
  frame?: boolean
  source: string
  receiver: [number, number]
  pieces: { ends: [number, number][], color: string, selected: boolean }[]
  rays: { from: [number, number], color: string, selected: boolean }[]
  /** What the map shows when the pieces first appear: the pieces that make the level. */
  overview: [number, number][]
  /** The opened piece's ends and rays, which the map frames as it opens. */
  opened: { index: number, points: [number, number][] } | null
}

/** How all of an opened row's sound arrives in calm air (asked with `source=`): its pieces, every
 *  one computed, and the share of the energy reaching the point whose rays see it (`open`), bend
 *  over a building or wall, or bend over terrain, each with what buildings and terrain take of it
 *  (dB, negative). Kinds no ray takes are left out. */
export interface PieceArrival {
  pieces: number
  edges: { edge: 'open' | 'buildings' | 'terrain', share: number, screening_db: number }[]
  /** On a building click, the single wall where this source is loudest. */
  facade?: FacadeReceiver
}

/** One of an opened row's loudest pieces (asked with `source=`). */
export interface PopupPiece {
  source_type: string
  /** Its contributor group's id: the row's, or one of the row's parts'. */
  id: string
  /** [lat, lon] ends; one for a point source. */
  ends: [number, number][]
  distance_m: number
  /** A-weighted emission (per metre of a line). */
  emission: PeriodLevels
  received: PeriodLevels
  /** How its sound reaches the point, summed over its rays, as a row's. */
  path: SourcePath
  metadata: ContributorMetadata | null
  trace: PieceTrace | null
  /** Every ray the piece was summed over: [lat, lon] it leaves from, the in-plane angle it stands
   *  for (rad; 0 for a point source, its one ray), the Lden it delivers (null: silent), its terms
   *  and, in the piece's own run (`piece=`), the terrain under it. */
  rays: [number, number, number, number | null, RayTerms, RayProfile?][]
}

/** One ray's terms (dB, losses positive): ground and screening in calm air and downwind,
 *  screening alone in calm air and downwind, the air's absorption; then its slant length (m);
 *  then the tree crowns in calm air and downwind. */
export type RayTerms = [number, number, number, number, number, number, number, number]

export type UnmodelledSiteKind =
  | 'military_range'
  | 'military_training_area'
  | 'military_danger_area'

/** A nearby mapped source whose noise is not included in the modelled level (an active military
 *  firing range, training area or danger area within notification distance). */
export interface UnmodelledSite {
  /** Stable 16-hex outline id (matches `/api/source-outline/:id`). */
  id: string
  source_type: string
  kind: UnmodelledSiteKind
  name: string
  /** True strictly when the click stands inside the site polygon (outside any inner hole). */
  inside: boolean
  /** Horizontal distance to the nearest boundary edge in metres (0 when inside, >= 1 outside). */
  distance_m: number
  area_m2: number
}

export interface PopupUpdate {
  seq: number
  /** True until every ring within the reach is read: the numbers shown are valid, but still refined. */
  partial: boolean
  center: [number, number]
  elevation_m: number
  /** The receiver reflection bonus of the surroundings (dB). */
  reflection_db?: number
  /** The place's weather (final update): per period the percent of the time the weather bends
   *  sound down along each of 16 bearings (the direction it travels, clockwise from north), and
   *  the air's absorption per octave band, 63 Hz to 8 kHz (dB/km). */
  weather?: { favourable_percent: number[][], alpha_db_per_km: number[] } | null
  building: BuildingAnswer | null
  /** Outdoor surroundings within 200 m (final update, when matching heatmap tiles exist). */
  surroundings?: PopupSurroundings | null
  total_lden: Level
  total: PeriodLevels
  sources: LayerLevels[]
  top_contributors: Contributor[]
  /** The loudest flights by Lmax, loudest first; empty when no aircraft are heard. */
  top_flights: TopFlight[]
  /** Nearby unmodelled industrial annotations (active military ranges / training areas) within
   *  notification distance; omitted when none lie within reach. */
  unmodelled?: UnmodelledSite[]
  /** With the final update only. */
  percentiles?: PopupPercentiles | null
  loudness?: PopupLoudness | null
  /** Everything the list leaves out, together: its share of the place's loudness, a fraction (the
   *  final update's). */
  rest_share?: number | null
  /** An opened row's 24 loudest pieces, loudest first, and how all of it arrives (the final
   *  update, when asked with `source=`). */
  pieces?: PopupPiece[]
  arrival?: PieceArrival
  stats: PopupStats
}

/** The last line of a failed click: the answer is incomplete and must not be shown as final. */
export interface PopupError {
  error: string
}
