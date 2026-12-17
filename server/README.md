# Server routes for the map, heatmap archives and streamed point answers

Fastify on Node 24 (TypeScript run as is, no build step). It serves the built map, the heatmap
tiles, the data layers, the geocoder proxies, the area reachable from a place, the places to stay,
the optional sign-in, the streamed popup, and takes the reports of what fails in visitors' browsers:

| route | answer |
|---|---|
| `GET /api/popup?lat=&lon=[&year=][&address=1][&source=ID,...[&piece=K]]` | one click, streamed as `application/x-ndjson` (below) |
| `GET /api/source-outline/:id[?year=]` | the site's mapped parts as a GeoJSON FeatureCollection, empty without a boundary; `id` is 16 lowercase hex digits, `year` one of `QM_YEARS` (the first by default), otherwise 400; 503 when that year's outline file was absent at startup; `no-cache` |
| `GET /api/tiles-manifest/7` | the published heatmap generation for the HM3 decoder: `{year, build, zoom, layers}` |
| `GET /api/tiles/:build/:layer/:z/:x/:y.bin` | one HM3 tile, Brotli, immutable; a missing tile is an empty 200 |
| `GET /api/basemap/:z/:x/:y.mvt` | one vector tile of the standard base map as the archive of `QM_BASEMAP_DIR` stores it (MVT, gzip); a missing tile is 204; kept a day |
| `GET /api/basemap/fonts/:fontstack/:range.pbf`, `GET /api/basemap/sprites/:file` | the glyphs of the base map's labels and the sprite sheet of its icons (`light.json`, `light.png` and their `@2x`); 404 for any other name; kept a day |
| `GET /api/raster/:layer/:z/:x/:y.png[?year=]` | one 256-pixel map tile of a data layer, drawn by `qm-raster` from the default year (`QM_YEARS`'s first entry; another `?year=` is 400): `elevation`, `forest`, `hard` (zoom 10-16), `buildings`, `barriers`, `traffic` (13-16), `trains` (11-16) and `others` (12-16); 400 for no such tile, 503 when eight draw and 256 wait, 500 when the drawing failed; kept an hour |
| `GET /api/search?q=&lat=&lon=`, `GET /api/reverse?lat=&lon=` | address suggestions, a house number's marked `address: true`, and place names (public Photon geocoder) |
| `GET /api/isochron?lat=&lng=&minutes=&modes=` | the area reachable from a point in `minutes` (a whole number from 1 to 120) on foot and by car (`modes`: `walk`, `car` or both, comma separated), drawn by the Valhalla router of `QM_VALHALLA_URL`: a GeoJSON FeatureCollection of one polygon a mode, each with `{mode, minutes}`, the car's first so that the walk's draws over it; a mode the router failed is left out and the others kept; only the point and the minutes leave; 400 for a wrong query, 502 when no mode was drawn; limited per client like the popup |
| `GET /api/stay?swlat=&swlng=&nelat=&nelng=&checkin=&checkout=[&adults=][&type=][&minstars=][&minscore=]` | the places to stay with a room in a view (a box within ±180°) for a stay (calendar dates `YYYY-MM-DD`, check-in from today in UTC), hotels or the rest (`type=hotel`, `rental`, both when absent), from Stay22: `{listings, nights, currency, expiresIn, failure}`, each listing at its cheapest supplier's price for the whole stay, all of them gone after `expiresIn` seconds (Stay22's 55 minutes from when they were asked; kept in memory till then, never after, and `no-store`), `failure` saying what part of the search failed when the rest is answered (such an answer is not kept); the view (its middle 16° when wider) is answered for its box moved out to a grid of 1, 2 or 5 times a power of ten, at most a quarter of the view's longer side; 400 for a wrong query or one Stay22 refuses (in its words), 502 when Stay22 fails, 503 without a Stay22 account and, with `Retry-After`, when Stay22 is asked too often: the key's 150 calls a minute are spent, the visitor's 50 of them are (an IPv4 address or an IPv6 /64), four searches run, or Stay22 answered 429 (believed up to a minute); limited per client like the popup |
| `POST /api/auth/email` `{email}` | mails a sign-in link to `{origin}/signin#{token}` with its six-digit code: `{challenge}`, the one the code is typed with on this page, the same answer whether or not the address has an account, and without a mail once the address had its three links of the hour; 400 for no plain-ASCII address, 502 when the mail could not be sent (that link neither works nor counts), 503 once the server sent its 50 sign-in mails of the day; ten a client an hour |
| `POST /api/auth/link` `{token}` | the address a link signs in, `{email}`, while it works (15 minutes, once): uses nothing; else 404; thirty a client an hour, with the next |
| `POST /api/auth/link/use` `{token}` | signs in with the link, once: the `__Host-qm_session` cookie (HttpOnly, Secure, SameSite=Lax, 180 days, renewed at most daily while used); else 404 |
| `POST /api/auth/code` `{challenge, code}` | signs in the page that asked for the link with the mail's code, once, as the link does: the cookie and 204; 400 for no challenge or no six digits, 404 for a wrong, ended or used code (the fifth wrong one ends the code, its link stays); ten a client an hour |
| `GET /api/me` | returns `{email, titles, recent}`, up to 200 saved names and 50 recent places. A signed-out visitor gets 401. |
| `PUT /api/places/title` `{lat, lng, anchor, title, updatedAt}` | names the point whose history row first opened at `anchor: {lat, lng}`, within 30 m. A null title removes the name. Older clients omit the anchor and edit the nearest name. Returns `{titles}`. |
| `PUT /api/places/recent` `{recent, anchored}` | replaces the history and returns 204. With `anchored: true`, each row is identified by its exact first click. Older lists group points within 30 m. |
| `POST /api/places/import` `{titles, recent, anchored}` | merges the browser's names into the account. Existing account history takes precedence. Returns `{titles, recent}`. |
| `POST /api/auth/signout`, `DELETE /api/me` | signs out; deletes the account, its recordings and photos, its places, its sessions and its links not yet used |
| `PUT /api/media/:id` | keeps a recording (`audio/wav`: 16-bit PCM, one channel, 8-96 kHz, at most 28.8 M samples, ten minutes at 48 kHz) or a photo (`image/jpeg`, at most 16,000,000 bytes, kept as it came, its metadata and anything after its image with it) at a place, under `:id`, 32 hex digits the page chose; `X-Quietmap-Media` is URI-encoded JSON `{lat, lng, takenAt, details}` (`details` an object of at most 4,096 characters): the item `{id, kind, lat, lng, takenAt, bytes, durationS}`; the same bytes again answer the item kept, other bytes under its id 409; 400 for a wrong body or header, 413 too large, 507 when the account keeps 200 items or 2 GiB or the disk has less than 100 GiB free; checked before the body is read; sixty a client an hour |
| `PATCH /api/media/:id` | one part of an upload in parts (`../frontend/src/lib/upload-in-parts.ts`), at most 4 MiB, with the whole upload's headers and `Upload-Offset`, `Upload-Length` and, for `audio/flac`, `X-Quietmap-Samples`, all judged before its body is read: an empty first part begins the upload and holds its room; a part where the upload stands answers 204 with the new `Upload-Offset`, the last the item kept (a FLAC rebuilt to its WAV to the bit); a part elsewhere 409 with where it stands, unread; 503 with `Retry-After` while the upload is being kept; the refusals of a whole upload; only a part that begins an upload counts against the sixty an hour |
| `PUT /api/media/anonymous/:id`, `PATCH /api/media/anonymous/:id` | a take recorded without an account, with `X-Quietmap-Device` (the browser's random id, 32 hex digits) and `X-Quietmap-Media` `{lat, lng, takenAt}` and nothing else: whole, a WAV with its length said (411), or in parts, a WAV or a FLAC as `PATCH /api/media/:id` takes them: kept without an owner and shown to nobody; ten a client an hour, twenty a device a day and 500 takes or 2 GiB a day from all (429 with `Retry-After` when it reopens), 507 past 20 GiB unclaimed or the disk's floor, 503 with `Retry-After` while four such bodies are read |
| `POST /api/media/claim` | with `X-Quietmap-Device` and no body: the signed-in account becomes the owner of that device's takes, as many as its room takes, `{claimed, left}`; thirty a client an hour |
| `GET /api/media?lat=&lng=` | the account's items within 30 m of a point, the latest first: `{items}` |
| `GET /api/media/:id`, `DELETE /api/media/:id` | the item's file to its account alone (ranges, uncompressed, `nosniff`); deletes it with its file: 204; else 404 |
| `POST /api/error-report` `{message, stack, page}` | what failed in a visitor's browser (`../frontend/src/lib/error-report.ts`), text of at most 1,000, 8,000 and 1,000 characters, the page's path alone, sent without cookies: written as one line of the server's log, `"msg":"browser error"` with `browserError: {message, stack, page, userAgent}` and the time, nothing else of the request; 204; 400 for anything that is no such report (text too), 415 for a form, 413 beyond 32 KiB; ten a client an hour, refused ones too; 503 with `Retry-After` once the server wrote 1,000 that day |
| `GET /signin` | the map's page a link opens (`../frontend/src/components/SignInPage.tsx`), never in another site's frame |
| everything else | the built frontend (`../frontend/dist`, the build it points to as the server starts), or a 404 |

A request that changes anything must come from the map's own origin (`QM_PUBLIC_ORIGIN`): its
`Origin` header is checked. One that changes an account names it in `X-Quietmap-Account`, and is
refused with 409 when this browser has signed in as another since. A longitude from a repeated
world copy of the map is wrapped. An address that asked for a link is forgotten an hour later and a
session when it ends (checked every ten minutes). Every account answer is `no-store`, and every
sign-in route answers 503 without the four `QM_ACCOUNTS_DB`, `QM_PUBLIC_ORIGIN`, `QM_MAIL_KEY_FILE`
and `QM_MAIL_FROM`. The recordings and photos lie beside the database, in
`<QM_ACCOUNTS_DB>-media/<account id>/`.

## The popup stream

`/api/popup` runs `qm-popup --prepared DIR --year YEAR --lat LAT --lon LON` for the click and
forwards every line it prints as one line of the response, flushed at once: the first after the
clicked tile and its neighbours are read, later ones as rings are added. Each line is the whole
answer so far (`partial` is true until the last one), never a delta; the fields are those of
`qm-popup` (`frontend/src/types/noise.ts`). `address=1` marks a house-number search result, which
outdoors opens the building whose outline passes within 1 m (`--address 1`). `source=ID,...` (an
opened row's sound path, its parts' group ids) adds how all of it arrives and its loudest pieces with
their data and rays (`--source`); with `piece=K` only its Kth loudest piece, each ray with the ground
and walls under it (`--piece`); the benchmark's `--exact` is never passed.

- `400` with `{"error"}`: `lat` must be a number within ±85.05, `lon` a number (wrapped to
  -180..180), `year` one of `QM_YEARS` (the first when absent), `address` 1 when given, `source` one
  to 32 ids of 16 lowercase hex digits when given, `piece` 0 to 23 with a source.
- `503` with `{"error"}` and `Retry-After`: every slot computes and the queue is full. A few clicks
  compute at once (each uses every core); two per slot may wait.
- `429`: more than 5 requests per second from one client (an IPv4 address or an IPv6 /64), as for
  the geocoder and the places to stay. Tiles are never limited, local unproxied callers never are.
- A child that fails, exits without a final update, writes something that is no update, or runs
  longer than 30 s ends the stream with one line `{"error": "..."}` in words for the visitor; the
  exit status and stderr go to the server log. The updates before it are incomplete.
- A client that disconnects has its child killed at once, whether it computes or waits.

The response is never compressed and says `Cache-Control: no-store, no-transform` and
`X-Accel-Buffering: no`: a proxy in front must pass it through unbuffered, and it must pass the
visitor's address in `X-Forwarded-For` (forwarding headers are trusted from loopback only).

Industrial boundaries are read separately from `<QM_PREPARED_DIR>/<year>/source-outlines.sqlite`,
opened read-only at startup. The browser asks for an outline when the site's row opens.

## Environment

| variable | meaning |
|---|---|
| `PORT` | the port to listen on (required) |
| `HOST` | the address to listen on; default `127.0.0.1` |
| `QM_POPUP_BIN` | the `qm-popup` executable (`cargo build --release` writes `target/release/qm-popup`) |
| `QM_RASTER_BIN` | the `qm-raster` executable (`target/release/qm-raster`), which draws the data layers |
| `QM_PREPARED_DIR` | the prepared release: one directory per year beside the global tables |
| `QM_YEARS` | comma-separated years the release serves, e.g. `2026,2025`; the first is the default |
| `QM_TILES_DIR` | the heatmap tiles: `current.json` and the `{layer}.{build}.pmtiles` archives it names |
| `QM_BASEMAP_DIR` | the standard base map, optional: `planet.pmtiles` (a Protomaps planet archive of OpenStreetMap, a regular file, replaced only while the server is stopped), `fonts/<fontstack>/<range>.pbf` and `sprites/light{,@2x}.{json,png}` (Protomaps' basemaps-assets); without it the base map's routes answer 404 and the noise is drawn on blank paper |
| `QM_POPUP_CONCURRENCY` | clicks computed at the same time; default `2` |
| `QM_NOINDEX` | `1` marks every response `X-Robots-Tag: noindex` (a host search engines must skip) |
| `QM_PHOTON_URL` | the Photon geocoder's base URL for search and place names; default the public `https://photon.komoot.io` |
| `QM_VALHALLA_URL` | the Valhalla router's base URL for `/api/isochron`; default FOSSGIS's public `https://valhalla1.openstreetmap.de`, for development only (its terms allow a call a second and no production service) |
| `STAY22_AID`, `STAY22_API_KEY` | the Stay22 affiliate id and API key the places to stay are searched with; without them `/api/stay` answers 503 (Stay22 answers no search without a key) |
| `QM_ACCOUNTS_DB` | the optional sign-in's SQLite file: accounts, sessions, links and places; only tokens' SHA-256 are kept |
| `QM_PUBLIC_ORIGIN` | the map's own origin, e.g. `https://quietmap.org`: the links point there and only its pages change an account |
| `QM_MAIL_KEY_FILE`, `QM_MAIL_FROM` | the file holding the mail API's key (Resend) and the sender of the sign-in mails, e.g. `Quiet Map <sign-in@quietmap.org>` |

The server refuses to start without either binary, a year directory or the tiles directory, with a
base map directory named that is none, with only one of the two Stay22 values, with only some of
the sign-in's four, or when the frontend bundle (`map-year.json`) or the tiles manifest
(`current.json`) disagrees with `QM_YEARS`.

How to build, run and test it is in the repository's `README.md`; its tests (`npm --prefix server
run check`) run the popup route against a fake `qm-popup`, with Stay22 mocked.
