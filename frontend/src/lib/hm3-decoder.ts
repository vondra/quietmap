// Restore HM3's fixed PNG Paeth prediction after native HTTP Brotli decompression; the header tells
// the quantity a tile holds.

export const TILE_PX = 512
/** No level: a building without an outdoor wall. The archive also marks the squares the painter
 *  left out with it (`silenceUnpaintedSquares`). */
export const HM3_NO_LEVEL = 255
/** Silence: under 1/16 sone (Nden) or under 0 dB (Lden), or no source near enough to be heard. A
 *  tile absent from the archive is all this. */
export const HM3_SILENCE = 254
/** The zoom of the squares the painter paints whole or leaves out. */
const SQUARE_ZOOM = 12
const HEADER_BYTES = 6
export const HM3_VERSION = 7

/** The two quantities of the map: Nden (sone) in half-phon cells, Lden in half-decibel cells. */
export type Metric = 'nden' | 'lden'

/** Each quantity's tile header: its magic and version (the painter's `paint/src/hm3.rs`). */
const HEADERS: Record<Metric, { magic: string; version: number }> = {
  nden: { magic: 'HM3 ', version: HM3_VERSION },
  lden: { magic: 'HMD ', version: 1 },
}
// A retired decoder keeps its immutable build when its manifest endpoint disappears.
export const HM3_MANIFEST_URL = `/api/tiles-manifest/${HM3_VERSION}`

/** A cell byte's loudness (sone): silence and no level none. The one place the byte decoding
 *  lives — the renderer's palette and the hover read through it. */
export const HM3_BYTE_SONE = (() => {
  const table = new Float32Array(256)
  for (let byte = 0; byte < HM3_SILENCE; byte++) table[byte] = 2 ** ((byte - 80) / 20)
  return table
})()

/** A cell byte's level of its quantity: phon for Nden, dB for Lden (silence and no level none). */
export function cellLevel(byte: number): number {
  return byte / 2
}

/** The cell byte (unrounded) of a level of `metric`: sone for Nden (80 one sone, a doubling 20), dB
 *  for Lden (twice the decibels). */
export function cellByte(metric: Metric, level: number): number {
  return metric === 'lden' ? 2 * level : 80 + 20 * Math.log2(level)
}

interface DecodedHM3Tile {
  /** `TILE_PX * TILE_PX` cells, row-major (py * TILE_PX + px). */
  cells: Uint8Array
  /** Layer discriminator from the header (frontend palette/legend metadata). */
  sourceId: number
  /** The quantity its header names. */
  metric: Metric
}

/**
 * Fetch + decode one HM3 tile. The server sends `Content-Encoding: br`, so the
 * browser decompresses transparently, then we restore the predicted cells.
 * Returns `null` for a tile absent from the archive — every cell silent —
 * which the server answers as a 200 with an empty body. Throws on an HTTP
 * error or a header/version mismatch: a failed tile is not an absent one.
 */
export async function fetchAndDecodeHM3(
  url: string,
  signal?: AbortSignal,
  priority?: 'low' | 'high' | 'auto',
): Promise<DecodedHM3Tile | null> {
  // `priority` is a Chromium fetch hint (ancestor previews yield to sharp
  // tiles); browsers without it ignore the field.
  const res = await fetch(url, { signal, priority } as RequestInit)
  if (!res.ok) throw new Error(`fetch ${url}: ${res.status}`)
  const buf = await res.arrayBuffer()
  if (buf.byteLength === 0) return null
  const tile = decodeHM3(buf)
  silenceUnpaintedSquares(tile.cells, Number(url.split('/').at(-3)))
  return tile
}

/** The painter leaves out a square that holds no source and hears none: a square of a tile at `zoom`
 *  without a level in any cell becomes silent. */
function silenceUnpaintedSquares(cells: Uint8Array, zoom: number): void {
  const side = Math.max(1, TILE_PX >> Math.max(0, SQUARE_ZOOM - zoom))
  for (let top = 0; top < cells.length; top += side * TILE_PX) {
    for (let corner = top; corner < top + TILE_PX; corner += side) {
      const rows = corner + side * TILE_PX
      let painted = false
      for (let row = corner; row < rows && !painted; row += TILE_PX) {
        for (let at = row; at < row + side && !painted; at++) painted = cells[at] !== HM3_NO_LEVEL
      }
      for (let row = corner; row < rows && !painted; row += TILE_PX) {
        for (let at = row; at < row + side; at++) cells[at] = HM3_SILENCE
      }
    }
  }
}

/** PNG's Paeth predictor, including the specified left/above/corner tie order. */
export function paethPrediction(left: number, above: number, upperLeft: number): number {
  const estimate = left + above - upperLeft
  const leftDistance = Math.abs(estimate - left)
  const aboveDistance = Math.abs(estimate - above)
  const cornerDistance = Math.abs(estimate - upperLeft)
  return leftDistance <= aboveDistance && leftDistance <= cornerDistance ? left
    : aboveDistance <= cornerDistance ? above : upperLeft
}

/** Validate the header, reverse fixed Paeth prediction modulo 256, and return the cell grid. */
export function decodeHM3(buf: ArrayBuffer): DecodedHM3Tile {
  const expected = HEADER_BYTES + TILE_PX * TILE_PX
  if (buf.byteLength !== expected) {
    throw new Error(`HM3 size ${buf.byteLength} != ${expected} (Content-Encoding: br missing?)`)
  }
  const bytes = new Uint8Array(buf)
  const magic = String.fromCharCode(bytes[0], bytes[1], bytes[2], bytes[3])
  const metric = (Object.keys(HEADERS) as Metric[]).find(each => HEADERS[each].magic === magic)
  if (!metric) throw new Error(`not HM3 (magic = "${magic}")`)
  if (bytes[4] !== HEADERS[metric].version) {
    throw new Error(`${magic.trim()} version ${bytes[4]} is not ${HEADERS[metric].version}`)
  }
  if (bytes[5] > 6) throw new Error(`unknown HM3 layer ${bytes[5]}`)
  const cells = bytes.subarray(HEADER_BYTES)
  // Row by row, so that the edges (nothing above the first row, nothing left of a row's first cell,
  // where Paeth predicts the one neighbour there is) need no test per cell.
  for (let at = 1; at < TILE_PX; at++) cells[at] += cells[at - 1]
  for (let row = TILE_PX; row < cells.length; row += TILE_PX) {
    cells[row] += cells[row - TILE_PX]
    for (let at = row + 1; at < row + TILE_PX; at++) {
      cells[at] += paethPrediction(cells[at - 1], cells[at - TILE_PX], cells[at - TILE_PX - 1])
    }
  }
  return { cells, sourceId: bytes[5], metric }
}
