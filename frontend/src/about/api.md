---
title: HTTP API and tiles
intro: Query noise for any point or building and read the painted map tiles.
---

<!-- SECTIONS -->

To compare two addresses, ask for the noise at each one. You get the same building or outdoor level and 200 m surroundings that the map shows. To read a whole area, use the [heatmap tiles](#heatmap-tiles). Both are public.

## Noise at a point or building

`GET /api/popup` streams newline-delimited JSON (`application/x-ndjson; charset=utf-8`), one complete update per line as concentric rings of tiles are read. Each line replaces the one before it. Wait for the line with `"partial": false` for the final answer (including loudness in sone, percentiles, source shares and 200 m surroundings).

```sh
curl -fsS "https://quietmap.org/api/popup?lat=41.898793&lon=12.481629" | tail -n 1
```

| Parameter | Required | Values |
|---|---|---|
| `lat` | yes | Latitude in decimal degrees, within ±85.05 |
| `lon` | yes | Longitude in decimal degrees (wrapped into −180..180) |
| `year` | no | Configured map year (default: current map year) |
| `address` | no | `1` for a house number's point: outdoors, it opens the building whose outline passes within 1 m |
| `source` | no | 1 to 32 comma-separated 16-hex contributor ids for segment rays |
| `piece` | no | Segment rank `0` to `23` (only with `source`) for ray terrain profiles |

For automated use, pin the map year and reject an error or incomplete last line. This example keeps the coordinates, year, modelled day–evening–night level, and night level together so the result can be cited. An unavailable value is JSON `null`.

```sh
set -o pipefail
curl -fsS 'https://quietmap.org/api/popup?lat=41.898793&lon=12.481629&year=2026' |
  jq -es 'last | select(.partial == false and (has("error") | not)) |
    {lat: 41.898793, lon: 12.481629, year: 2026,
     lden_db: .total_lden, night_db: .total.ln}'
```

Include the date retrieved and a [map link to the point](/#lat=41.898793&lng=12.481629&z=16&d=41.898793,12.481629&m=lden) when citing the model. The same map year may be corrected over time. An outdoor model estimate does not describe the noise inside a building.

An invalid parameter returns HTTP `400` with `{"error": "..."}`. If a calculation fails mid-stream, the final line is `{"error": "..."}` and earlier partial lines are incomplete.

### Building and point answers

When `(lat, lon)` falls outdoors, the answer is computed at that point, 4 m above ground. When it falls inside a building footprint, the answer is the wall-length-weighted mean of every exposed façade receiver — anchored to the building's physical exterior, so any coordinate inside the same building produces the same level and surroundings. With `address=1` a point outdoors within 1 m of a building's outline answers for that building, the nearest one when two are that close: house numbers are often mapped on the outline or just off the wall.

| Field | Unit / type | Meaning |
|---|---|---|
| `partial` | boolean | `true` on intermediate ring updates, `false` on the final answer |
| `center` | `[lat, lon]` | Requested coordinate |
| `building` | object or `null` | `{ id, height_m, facade_receivers, outline }` inside a building (`outline`: its rings of `[lat, lon]`, closed, the exterior first), and on the final update `most_exposed` and `least_exposed` when it has an exposed façade; `null` outdoors |
| `total_lden` | dB or `null` | Overall day-evening-night level (rounded to 0.1 dB; `null` when silent or unassessed) |
| `total` | `{ ld, le, ln, lden }` | Period levels (day 07–19, evening 19–23, night 23–07, Lden) |
| `loudness` | `{ nden_sone, mean_sone }` | Final update: ISO 532-1 loudness in sone (`nden_sone` and per-period `mean_sone`) |
| `surroundings` | Optional object with `radius_m`, `nden_sone`, `lden` | Outdoor noise within 200 m of the point or building boundary. The final update includes this field when at least one quantity has enough tile coverage and the request is for the whole place. |
| `sources` | array | Per-layer levels (`road`, `railway`, `industrial`, `building`, `ship`, `aircraft`), bounds, counts and final `nden_sone` / `share` |
| `top_contributors` | array | Up to 30 loudest contributors with `received`, `received_lden`, `distance_m`, final `nden_sone` and `share` |
| `top_flights` | array | Up to 10 loudest flights by peak level (`lmax_db`) with tracks on the final update |
| `percentiles` | object or `null` | Final update: `l5`, `l10`, `l50`, `l90` per period |
| `pieces`, `arrival` | array, object | Present when `source=` is asked; on a building click `arrival.facade` names the single wall where that source is loudest |

The Environmental Noise Directive assesses a dwelling at its building's most exposed façade (Directive (EU) 2015/996, Annex, section 2.8, as replaced by Delegated Directive (EU) 2021/1226); studies also use the least exposed one. `building.most_exposed` and `building.least_exposed` are the façade receivers with the highest and the lowest Lden, beside the mean the answer leads with:

| Field | Unit / type | Meaning |
|---|---|---|
| `receiver` | `[lat, lon]` | The receiver, 0.1 m in front of the wall and 4 m up |
| `bearing_deg` | degrees | The wall's outward direction, clockwise from north |
| `index` | integer | The receiver's place among the building's exposed receivers, as in `arrival.facade` |
| `total_lden`, `total` | dB, `{ ld, le, ln, lden }` | Its levels, as the answer's `total_lden` and `total` |

They are chosen among the receivers evaluated completely: every receiver of a building with up to eight, and in a larger one a draw of 8 or 16 walls by length together with the walls a quick pass over every wall finds the loudest and the quietest. Of equal levels the first receiver around the building is given.

### Nulls, silence and coverage

- **Levels (`dB`, `sone`):** `null` means no modelled source reaches the receiver in that period, or a building has zero exposed façades (`building.facade_receivers === 0`).
- The two surroundings values use twenty 10 m outdoor rings weighted by `1 − c/200`, where `c` is the ring midpoint in metres. Each quantity needs at least half the outdoor ring weight covered by tiles for the requested year. A covered cell below the scale contributes zero. If only loudness has enough coverage, `nden_sone` holds that value and `lden` is `null`. A building with zero exposed façades can still have surroundings measured from its boundary.

## Heatmap tiles

Open the [current tile manifest](/api/tiles-manifest/7) to get the map year, published build, native zoom and layers.

Each entry in `layers` gives its archive name in `file`. Use the layer's own `build` in the tile URL, or the top-level `build` if the layer omits it.

```text
GET /api/tiles/{build}/{layer}/{z}/{x}/{y}.bin
```

At zoom 13 the Rome coordinate above is in tile `13/4380/3044`, column 13, row 54 (counting from zero at the top left). Choose `total` for loudness in sone or `lden-total` for decibels. A tile uses `Content-Encoding: br` and immutable caching. An empty `200` response is silence: no source is near enough to the tile to be heard in it.

At a building both give the mean across its exposed façades; a tile [painted before that change](/about/the-noise-map#how-it-is-painted) still holds the building's loudest façade.

The layers `surroundings` (sone) and `lden-surroundings` (decibels) hold, in the same format and under the build of `total` or `lden-total`, the 200 m surroundings at each cell's centre: the `surroundings` a request for that point answers, and at a building's cells the building's. They are computed on request from the total's tiles, so the first request for a tile takes about a second; a tile is cached for a day. Below the manifest's `zoom` they are the same ring mean over that zoom's cells, with buildings among them.

<details>
<summary>Tile binary format (HM3 v7 and HMD v1)</summary>

After Brotli decompression, the first four bytes identify the quantity, the fifth gives its format version and the sixth the layer index (`0`–`6`). The next 262,144 bytes (`512 × 512`, row-major) use PNG's Paeth predictor (modulo 256, zero outside the tile).

- **Nden layers (`total`, `road`, …):** magic `HM3 ` + `0x07`. Each decoded byte `v` is `80 + 20 × log₂(sone)` (0.5 phon steps, `80` = 1 sone, `0` = 1/16 sone); `254` means below 1/16 sone; `255` means no level.
- **Lden layers (`lden-total`, `lden-road`, …):** magic `HMD ` + `0x01`. Each decoded byte `v` is `2 × Lden_dB` (0.5 dB steps from 0 to 126.5 dB); `254` means below 0 dB; `255` means no level.

A square the size of a zoom 12 tile (at zoom 3 and below a single cell) with `255` in every cell was not painted, because no source is near enough to be heard there: read it as silence. Any other `255` is a building without an outdoor wall.

The [map's decoder](https://github.com/vondra/quietmap/blob/main/frontend/src/lib/hm3-decoder.ts) reads both formats.

</details>

## Rate limits and terms

- `/api/popup` is rate-limited per client (5 requests per second, returning HTTP `429` with `Retry-After`), queued up to a short limit (`503` with `Retry-After` when busy) and capped at 30 s per request.
- The manifest and tiles have no request-rate limit.
- Attribution and licence rules are on [Terms of use](/about/terms) and [Data sources](/about/data-sources).
