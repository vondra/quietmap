---
title: HTTP API and tiles
intro: Query noise for any point or building and read the painted map tiles.
---

<!-- SECTIONS -->

External apps and scripts read the same endpoints the web map uses: `/api/popup` computes the exact level for any point or building on the spot, and `/api/heatmap/hm3-v7/manifest.json` publishes the painted map tiles. There is no separate API key or endpoint.

## Noise at a point or building

`GET /api/popup` streams newline-delimited JSON (`application/x-ndjson; charset=utf-8`), one complete update per line as concentric rings of tiles are read. Each line replaces the one before it. Wait for the line with `"partial": false` for the final answer (including loudness in sone, percentiles, source shares and 200 m surroundings).

```sh
curl -sS "https://quietmap.org/api/popup?lat=41.898793&lon=12.481629" | tail -n 1
```

| Parameter | Required | Values |
|---|---|---|
| `lat` | yes | Latitude in decimal degrees, within ±85.05 |
| `lon` | yes | Longitude in decimal degrees (wrapped into −180..180) |
| `year` | no | Configured map year (default: current map year) |
| `source` | no | 1 to 32 comma-separated 16-hex contributor ids for segment rays |
| `piece` | no | Segment rank `0` to `23` (only with `source`) for ray terrain profiles |

An invalid parameter returns HTTP `400` with `{"error": "..."}`. If a calculation fails mid-stream, the final line is `{"error": "..."}` and earlier partial lines are incomplete.

### Building and point answers

When `(lat, lon)` falls outdoors, the answer is computed at that point, 4 m above ground. When it falls inside a building footprint, the answer is the wall-length-weighted mean of every exposed façade receiver — anchored to the building's physical exterior, so any coordinate inside the same building produces the same level and surroundings.

| Field | Unit / type | Meaning |
|---|---|---|
| `partial` | boolean | `true` on intermediate ring updates, `false` on the final answer |
| `center` | `[lat, lon]` | Requested coordinate |
| `building` | object or `null` | `{ id, height_m, facade_receivers }` inside a building; `null` outdoors |
| `total_lden` | dB or `null` | Overall day-evening-night level (rounded to 0.1 dB; `null` when silent or unassessed) |
| `total` | `{ ld, le, ln, lden }` | Period levels (day 07–19, evening 19–23, night 23–07, Lden) |
| `loudness` | `{ nden_sone, mean_sone }` | Final update: ISO 532-1 loudness in sone (`nden_sone` and per-period `mean_sone`) |
| `surroundings` | `{ radius_m, nden_sone, lden }` or `null` | Final update: outdoor noise within 200 m of the point or building boundary, buildings masked out; `null` when no year-matched tiles exist or covered ring weight is below 50 % |
| `sources` | array | Per-layer levels (`road`, `railway`, `industrial`, `building`, `ship`, `aircraft`), bounds, counts and final `nden_sone` / `share` |
| `top_contributors` | array | Up to 30 loudest contributors with `received`, `received_lden`, `distance_m`, final `nden_sone` and `share` |
| `top_flights` | array | Up to 10 loudest flights by peak level (`lmax_db`) with tracks on the final update |
| `percentiles` | object or `null` | Final update: `l5`, `l10`, `l50`, `l90` per period |
| `unmodelled` | array | Omitted when none; nearby unmodelled sites (e.g. active military ranges) |
| `pieces`, `arrival` | array, object | Present when `source=` is asked; on a building click `arrival.facade` names the single wall where that source is loudest |

### Nulls, silence and coverage

- **Levels (`dB`, `sone`):** `null` means no modelled source reaches the receiver in that period, or a building has zero exposed façades (`building.facade_receivers === 0`).
- **Surroundings:** `nden_sone` and `lden` are evaluated independently over twenty 10 m outdoor rings with linear weight `1 − c/200`. Assessed silence (below the tile scale) counts as covered and returns `0` (not `null`); unpainted cells do not count. Each quantity is `null` if less than 50 % of the ring weight is covered — so on older Nden-only tiles `nden_sone` is returned while `lden` is `null`. A building with zero exposed façades still returns `surroundings` measured from its boundary.

## Heatmap tiles

The painted noise map is served as immutable Brotli-compressed 512×512 grids, discovered from one manifest:

```sh
curl -sS "https://quietmap.org/api/heatmap/hm3-v7/manifest.json"
```

The manifest returns `{ year, build, zoom, layers }`. Each entry in `layers` (`total`, `road`, `railway`, `industrial`, `building`, `ship`, `aircraft`, and when painted `lden-total` through `lden-aircraft`) carries its own immutable archive name `file` and optional per-layer `build`. Fetch a tile using that layer's build id (falling back to the top-level `build` when omitted):

```text
GET /api/tiles/{build}/{layer}/{z}/{x}/{y}.bin
```

Tiles are served with `Content-Encoding: br` and immutable caching. A missing tile returns an empty `200` response.

<details>
<summary>Tile binary format (HM3 v7 and HMD v1)</summary>

After Brotli decompression, each tile starts with a 6-byte header (5-byte magic + version, followed by a 1-byte layer index `0`–`6`) and 262,144 bytes (`512 × 512`, row-major) filtered with PNG's Paeth predictor (modulo 256, zero outside the tile):

- **Nden layers (`total`, `road`, …):** magic `HM3 ` + `0x07`. Each decoded byte `v` is `80 + 20 × log₂(sone)` (0.5 phon steps, `80` = 1 sone, `0` = 1/16 sone); `254` means assessed below 1/16 sone; `255` means unassessed.
- **Lden layers (`lden-total`, `lden-road`, …):** magic `HMD ` + `0x01`. Each decoded byte `v` is `2 × Lden_dB` (0.5 dB steps from 0 to 126.5 dB); `254` means assessed below 0 dB; `255` means unassessed.

Reference decoders live in [`tiles/src/hm3.rs`](https://github.com/vondra/quietmap/blob/main/tiles/src/hm3.rs) and [`frontend/src/lib/hm3-decoder.ts`](https://github.com/vondra/quietmap/blob/main/frontend/src/lib/hm3-decoder.ts).

</details>

## Rate limits and terms

- `/api/popup` is rate-limited per client (5 requests per second, returning HTTP `429` with `Retry-After`), queued up to a short limit (`503` with `Retry-After` when busy) and capped at 30 s per request.
- `/api/heatmap/hm3-v7/manifest.json` and `/api/tiles/...` are not rate-limited.
- Attribution and licence rules are on [Terms of use](/about/terms) and [Data sources](/about/data-sources).
