// Hermetic browser fixtures for heatmap cells, the basemap and streamed popup answers.
import { devices, expect, type Locator, type Page } from '@playwright/test'
import { HM3_MANIFEST_URL, HM3_SILENCE, HM3_VERSION, TILE_PX, paethPrediction } from '../src/lib/hm3-decoder'
import { MAP_YEAR } from '../src/lib/map-year'
import { lngLatToTileFloat, tileXToLng, tileYToLat } from '../src/lib/tile-math'
import { METRES_PER_DEGREE } from '../src/lib/place-rules'

export const FIXTURE_DB = 63
export const SOURCE_DB = 60
/** The loudness the hermetic tiles carry at the point: each layer's own, and the total's (not
 *  their sum: loudness does not add over layers). */
export const ROAD_SONE = 8
export const RAILWAY_SONE = 4
export const TOTAL_SONE = 11
/** Their Lden at the point (dB), in the `lden-` archives. */
export const ROAD_LDEN = 60
export const RAILWAY_LDEN = 57
export const TOTAL_LDEN = 62
/** The hermetic world's published zoom (a z12 world, while the served heatmap is z13: the
 *  frontend must take its tile ceiling from the manifest). */
export const TILE_Z = 12

const BLACK_PNG = Buffer.from(
  'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=',
  'base64',
)

export type PixelCenter = {
  lat: number
  lng: number
  tx: number
  ty: number
  px: number
  py: number
}

/** Web Mercator y of a latitude: 0 at the world's north edge, 1 at its south edge. */
const mercatorY = (lat: number) => lngLatToTileFloat(0, lat, 0)[1]

/** Snap a geographic point to the exact HM3 receiver lattice at tile zoom `z`. */
export function hm3PixelCenter(lat: number, lng: number, z = TILE_Z): PixelCenter {
  const worldPixels = 2 ** z * TILE_PX
  const gx = Math.floor((lng + 180) / 360 * worldPixels)
  const gy = Math.floor(mercatorY(lat) * worldPixels)
  const x = (gx + 0.5) / worldPixels
  const y = (gy + 0.5) / worldPixels
  return {
    lat: tileYToLat(y, 0),
    lng: tileXToLng(x, 0),
    tx: Math.floor(gx / TILE_PX),
    ty: Math.floor(gy / TILE_PX),
    px: gx % TILE_PX,
    py: gy % TILE_PX,
  }
}

/** The clicked point of the hermetic world, the map's centre. */
export const POINT = hm3PixelCenter(49.8486, 14.1639)

/** A phone: the popup is the bottom sheet over the lower half of the map. */
export const PHONE = {
  viewport: { width: 390, height: 844 },
  deviceScaleFactor: 1,
  userAgent: devices['Pixel 5'].userAgent,
  isMobile: true,
  hasTouch: true,
}

/** An iPhone's screen and browser name, in the Chromium the specs run: a phone too. */
export const IPHONE = {
  viewport: { width: 393, height: 659 },
  deviceScaleFactor: 1,
  userAgent: devices['iPhone 15'].userAgent,
  isMobile: true,
  hasTouch: true,
}

/** The phone standing at the test's point, sure of itself to 8 m. */
export const STANDING = { latitude: POINT.lat, longitude: POINT.lng, accuracy: 8 }
/** The open place's microphone, on a touch screen. */
export const microphone = (page: Page) => page.getByTestId('open-place').getByRole('button', { name: 'Record the sound here' })

export function mapUrl(point: PixelCenter, layers = 'road', zoom = TILE_Z): string {
  return `/#lat=${point.lat}&lng=${point.lng}&z=${zoom}&bm=terrain&ro=${layers}`
}

/** The address of a task's link, /?record, with the map's view at the test's point and no place named. */
export const RECORD_LINK = `/?record${mapUrl(POINT).slice(1)}`
/** The address Safari is opened with by the hand-over of the place the phone opened. */
export const HANDED = `/?browser=here${mapUrl(POINT).slice(1)}&d=${POINT.lat},${POINT.lng}`
/** The phone `metres` up the road from where it stood first. */
export const walked = (metres: number, accuracy: number) => ({ latitude: POINT.lat + metres / METRES_PER_DEGREE, longitude: POINT.lng, accuracy })
/** The phone is given `fix`, and the page has it: the next one it is given is a later one. */
export async function told(page: Page, fix: { latitude: number, longitude: number, accuracy: number }) {
  await page.context().setGeolocation(fix)
  await page.waitForTimeout(300)
}
export const recording = (page: Page) => page.getByTestId('place-media').getByTestId('recording-time')
export const stop = (page: Page) => page.getByTestId('place-media').getByRole('button', { name: 'Stop' }).tap()
/** The phone answers the page's watches only when the test says so (`positionTold`). */
export const positionOnDemand = (page: Page) => page.addInitScript(() => {
  const watches = new Map<number, PositionCallback>()
  let asked = 0
  navigator.geolocation.watchPosition = found => { watches.set(++asked, found); return asked }
  navigator.geolocation.clearWatch = watch => void watches.delete(watch)
  Object.assign(window, { positionTold: (latitude: number, longitude: number) => [...watches.values()].forEach(found => found({ coords: { latitude, longitude, accuracy: 8 }, timestamp: Date.now() } as GeolocationPosition)) })
})
export const positionTold = (page: Page, lat = POINT.lat, lng = POINT.lng) =>
  page.evaluate(([lat, lng]) => (window as unknown as { positionTold: (...fix: number[]) => void }).positionTold(lat, lng), [lat, lng])
/** The browser's setting for the map on `name`, alone: `denied` refuses without a question, as for a site
 *  blocked; `prompt` asks, as before any answer. */
export async function setForTheMap(page: Page, name: 'geolocation' | 'microphone', setting: 'denied' | 'prompt') {
  const browser = await page.context().newCDPSession(page)
  const { targetInfo } = await browser.send('Target.getTargetInfo')
  await browser.send('Browser.setPermission', { permission: { name }, setting, browserContextId: targetInfo.browserContextId })
}
/** The brands the browser names itself by, as a phone's tells them: the test browser's own follow the
 *  Chromium that runs the tests. Chrome on Android, in its tab or a Custom Tab, names CHROME_BRANDS; an
 *  app's own browser, Android's WebView, WEBVIEW_BRANDS, under its app's own user agent too (Telegram's). */
export const brandsNamed = (page: Page, names: string[]) => page.addInitScript(names => {
  const brands = names.map(brand => ({ brand, version: '158' }))
  Object.defineProperty(Navigator.prototype, 'userAgentData', { get: () => ({ brands, mobile: true, platform: 'Android', getHighEntropyValues: async () => ({}) }) })
}, names)
export const CHROME_BRANDS = ['Chromium', 'Google Chrome', 'Not.A/Brand']
export const WEBVIEW_BRANDS = ['Not.A/Brand', 'Chromium', 'Android WebView']
/** The test browser's fake question gives the microphone whatever its setting, denied too: with this it
 *  refuses what is denied, as a browser does. */
export const microphoneAsSet = (page: Page) => page.addInitScript(() => {
  const ask = navigator.mediaDevices.getUserMedia.bind(navigator.mediaDevices)
  navigator.mediaDevices.getUserMedia = async constraints => {
    if ((await navigator.permissions.query({ name: 'microphone' })).state === 'denied') throw new DOMException('Permission denied', 'NotAllowedError')
    return ask(constraints)
  }
})
/** A take begun at the open place's microphone, recording from its `second`. */
export async function startRecording(page: Page, second = 2) {
  await microphone(page).tap()
  await expect(recording(page)).toHaveText(new RegExp(`^0:0[${second}-9]$`), { timeout: 15_000 })
}
/** `count` takes kept by the server (media-server.ts), the last one filed as `about` says. */
export async function expectFiled(kept: { about: unknown }[], about: Record<string, unknown>, count = 1, timeout = 30_000) {
  await expect.poll(() => kept.length, { timeout }).toBe(count)
  expect(kept[count - 1].about).toMatchObject(about)
}

/** An HM3 tile as the map serves it, Nden's or Lden's, of `layer`: `fill` in every cell, then `cells`
 *  writes its own (row-major), and the rows encoded by Paeth's prediction. */
export function hm3Encoded(lden: boolean, layer: number, cells: (grid: Buffer) => void = () => {}, fill = 255): Buffer {
  const tile = Buffer.alloc(6 + TILE_PX * TILE_PX, fill)
  tile.write(lden ? 'HMD ' : 'HM3 ', 0, 'ascii')
  tile[4] = lden ? 1 : HM3_VERSION
  tile[5] = layer
  cells(tile.subarray(6))
  for (let at = TILE_PX * TILE_PX - 1; at >= 0; at--) {
    tile[6 + at] -= paethPrediction(at % TILE_PX ? tile[6 + at - 1] : 0, at >= TILE_PX ? tile[6 + at - TILE_PX] : 0,
      at >= TILE_PX && at % TILE_PX ? tile[6 + at - TILE_PX - 1] : 0)
  }
  return tile
}

/** The test point's sone (or Lden in dB), one adjacent cell below the scale and the rest unassessed. */
const hm3Tile = (point?: PixelCenter, level?: number, lden = false) => hm3Encoded(lden, 1, grid => {
  if (!point || level == null) return
  grid[point.py * TILE_PX + point.px] = Math.round(lden ? 2 * level : 80 + 20 * Math.log2(level))
  if (point.px + 1 < TILE_PX) grid[point.py * TILE_PX + point.px + 1] = HM3_SILENCE
})

/** Replace the third-party basemap with a stable opaque-black tile. */
export async function mockTerrainBasemap(page: Page): Promise<void> {
  await page.route(/https:\/\/[abc]\.tile\.opentopomap\.org\/.*/, route => route.fulfill({
    status: 200,
    contentType: 'image/png',
    body: BLACK_PNG,
  }))
}

/** The map's own base map without a server: no tile anywhere, an empty sprite sheet, no glyph. */
async function mockOwnBasemap(page: Page): Promise<void> {
  await page.route('**/api/basemap/**', route => {
    const path = new URL(route.request().url()).pathname
    if (path.endsWith('.mvt')) return route.fulfill({ status: 204 })
    if (path.endsWith('.json')) return route.fulfill({ json: {} })
    if (path.endsWith('.png')) return route.fulfill({ contentType: 'image/png', body: BLACK_PNG })
    return route.fulfill({ contentType: 'application/x-protobuf', body: '' })
  })
}

type PopupSeam = {
  requests: string[]
  /** Requests aborted while their stream was still open. */
  aborted: number
  streams: { controller: ReadableStreamDefaultController<Uint8Array>; open: boolean }[]
}

/**
 * `/api/popup` answered in the page: every request gets a stream the test writes with
 * `sendPopupLine` and closes with `endPopup`. A route fulfilment would deliver the whole body at
 * once; this seam shows each streamed update the way the server sends it.
 */
async function installPopupSeam(page: Page): Promise<void> {
  await page.addInitScript(() => {
    const seam: PopupSeam = { requests: [], aborted: 0, streams: [] }
    ;(window as unknown as { __popup: PopupSeam }).__popup = seam
    const realFetch = window.fetch.bind(window)
    window.fetch = (input: RequestInfo | URL, init?: RequestInit) => {
      const url = String(input)
      if (!url.startsWith('/api/popup')) return realFetch(input, init)
      let controller!: ReadableStreamDefaultController<Uint8Array>
      const body = new ReadableStream<Uint8Array>({ start(c) { controller = c } })
      const stream = { controller, open: true }
      seam.requests.push(url)
      seam.streams.push(stream)
      init?.signal?.addEventListener('abort', () => {
        if (!stream.open) return
        stream.open = false
        seam.aborted += 1
        controller.error(new DOMException('aborted', 'AbortError'))
      })
      return Promise.resolve(new Response(body, { status: 200, headers: { 'content-type': 'application/x-ndjson' } }))
    }
  })
}

/** The points the page requested from `/api/popup`, in order, marked when asked as an address, with
 *  the row whose segments and the segment whose rays were asked for. */
export async function popupRequests(page: Page): Promise<{ lat: number; lng: number; address?: true; source?: string; piece?: number }[]> {
  const urls = await page.evaluate(() => (window as unknown as { __popup: PopupSeam }).__popup.requests)
  return urls.map(url => {
    const params = new URL(url, 'http://localhost').searchParams
    const [source, piece] = [params.get('source'), params.get('piece')]
    return {
      lat: Number(params.get('lat')),
      lng: Number(params.get('lon')),
      ...(params.get('address') === '1' ? { address: true as const } : {}),
      ...(source ? { source } : {}),
      ...(piece ? { piece: Number(piece) } : {}),
    }
  })
}

export async function abortedPopupRequests(page: Page): Promise<number> {
  return page.evaluate(() => (window as unknown as { __popup: PopupSeam }).__popup.aborted)
}

/** Write one line into the latest popup request's stream. */
export async function sendPopupLine(page: Page, line: object): Promise<void> {
  await page.evaluate((text) => {
    const { streams } = (window as unknown as { __popup: PopupSeam }).__popup
    streams[streams.length - 1].controller.enqueue(new TextEncoder().encode(`${text}\n`))
  }, JSON.stringify(line))
}

/** End a request (the latest by default), even when its last line already started another. */
export async function endPopup(page: Page, index = -1): Promise<void> {
  await page.evaluate((index) => {
    const { streams } = (window as unknown as { __popup: PopupSeam }).__popup
    const stream = streams.at(index)!
    stream.open = false
    stream.controller.close()
  }, index)
}

/** The road, railway and total tiles carry their fixture loudness at `point`, their `lden-` ones
 *  their Lden. */
export async function installHermeticMap(page: Page, point: PixelCenter): Promise<void> {
  await mockTerrainBasemap(page)
  await mockOwnBasemap(page)
  await installPopupSeam(page)
  await page.route(`**${HM3_MANIFEST_URL}`, route => route.fulfill({
    status: 200,
    contentType: 'application/json',
    body: JSON.stringify({
      year: MAP_YEAR,
      build: 'b1',
      zoom: TILE_Z,
      layers: {
        road: { build: 'b1', file: 'road.b1.pmtiles' },
        railway: { build: 'b1', file: 'railway.b1.pmtiles' },
        'lden-total': { build: 'b1', file: 'lden-total.b1.pmtiles' },
        'lden-road': { build: 'b1', file: 'lden-road.b1.pmtiles' },
        'lden-railway': { build: 'b1', file: 'lden-railway.b1.pmtiles' },
      },
    }),
  }))
  await page.route('**/api/tiles/b1/**/*.bin', route => {
    const match = new URL(route.request().url()).pathname
      .match(/^\/api\/tiles\/b1\/([^/]+)\/(\d+)\/(\d+)\/(\d+)\.bin$/)
    const source = match?.[1]
    const atPoint = match != null
      && Number(match[2]) === TILE_Z && Number(match[3]) === point.tx && Number(match[4]) === point.ty
    const lden = source?.startsWith('lden-') ?? false
    const level = lden
      ? { 'lden-road': ROAD_LDEN, 'lden-railway': RAILWAY_LDEN, 'lden-total': TOTAL_LDEN }[source!]
      : { road: ROAD_SONE, railway: RAILWAY_SONE, total: TOTAL_SONE }[source ?? '']
    return route.fulfill({
      status: 200,
      contentType: 'application/octet-stream',
      body: atPoint && level != null ? hm3Tile(point, level, lden) : hm3Tile(undefined, undefined, lden),
    })
  })
  await page.route('**/api/reverse?**', route => route.fulfill({
    status: 200,
    contentType: 'application/json',
    body: JSON.stringify({ place: 'E2E fixture' }),
  }))
}

let documents = 0
/** The row under the search field of the place opened by a tap on the map at POINT, in a new
 *  document each time (a query the map ignores). */
export async function openPoint(page: Page) {
  const tilePath = `/api/tiles/b1/road/${TILE_Z}/${POINT.tx}/${POINT.ty}.bin`
  const tileLoaded = page.waitForResponse(response => new URL(response.url()).pathname === tilePath && response.status() === 200)
  await page.goto(`/?e2e=${++documents}${mapUrl(POINT).slice(1)}`)
  await tileLoaded
  const { x, y } = await canvasCenter(page)
  await page.touchscreen.tap(x, y)
  return page.getByTestId('open-place')
}

/** Names the open place in its row under the search field on a phone: a tap on its name, the name,
 *  Enter. */
export async function renameOpenPlace(page: Page, name: string) {
  const field = page.getByTestId('open-place').getByTestId('place-title')
  await field.tap()
  await field.fill(name)
  await page.keyboard.press('Enter')
}

export async function canvasCenter(page: Page): Promise<{
  canvas: ReturnType<Page['locator']>
  x: number
  y: number
}> {
  const canvas = page.locator('canvas.maplibregl-canvas')
  await expect(canvas).toBeVisible()
  const box = await canvas.boundingBox()
  expect(box).not.toBeNull()
  return {
    canvas,
    x: box!.x + box!.width / 2,
    y: box!.y + box!.height / 2,
  }
}

/** Two animation frames: synchronize with the actual WebGL paint, not a timer. */
export async function afterPaint(page: Page): Promise<void> {
  await page.evaluate(() => new Promise<void>(resolve => {
    requestAnimationFrame(() => requestAnimationFrame(() => resolve()))
  }))
}

/** Decode a locator screenshot in-browser and return the RGBA at each of `at` (its pixels from the
 *  top left), by default at its exact centre. */
async function pngPixels(page: Page, png: Buffer, at?: { x: number; y: number }[]): Promise<number[][]> {
  return page.evaluate(async ({ source, at }) => {
    const image = new Image()
    image.src = source
    await image.decode()
    const canvas = document.createElement('canvas')
    canvas.width = image.width
    canvas.height = image.height
    const context = canvas.getContext('2d')!
    context.drawImage(image, 0, 0)
    return (at ?? [{ x: Math.floor(image.width / 2), y: Math.floor(image.height / 2) }])
      .map(({ x, y }) => [...context.getImageData(x, y, 1, 1).data])
  }, { source: `data:image/png;base64,${png.toString('base64')}`, at })
}

/** Decode a locator screenshot in-browser and return its exact centre RGBA. */
export async function pngCenterPixel(page: Page, png: Buffer): Promise<number[]> {
  return (await pngPixels(page, png))[0]
}

/** The painted map's RGBA at each [lat, lon] of `places`, the map centred on `center` at `zoom`
 *  (MapLibre draws the world 512 px wide at zoom 0). */
export async function mapPixels(
  page: Page,
  center: PixelCenter,
  places: readonly (readonly number[])[],
  zoom = TILE_Z,
): Promise<number[][]> {
  const canvas = page.locator('canvas.maplibregl-canvas')
  const box = (await canvas.boundingBox())!
  const worldPixels = 512 * 2 ** zoom
  const at = places.map(([lat, lng]) => ({
    x: Math.floor(box.width / 2 + (lng - center.lng) / 360 * worldPixels),
    y: Math.floor(box.height / 2 + (mercatorY(lat) - mercatorY(center.lat)) * worldPixels),
  }))
  await afterPaint(page)
  return pngPixels(page, await canvas.screenshot({ scale: 'css' }), at)
}

/** A finger dragging a phone sheet's handle down by `distance` px, as a visitor closes the sheet:
 *  Playwright's touchscreen only taps, so the touches are dispatched on the handle. */
export async function swipeDown(handle: Locator, distance = 160): Promise<void> {
  const box = (await handle.boundingBox())!
  const x = box.x + box.width / 2, top = box.y + box.height / 2
  const touch = (y: number) => [{ identifier: 0, clientX: x, clientY: y }]
  await handle.dispatchEvent('touchstart', { touches: touch(top), changedTouches: touch(top), targetTouches: touch(top) })
  for (const step of [1, 2, 3, 4]) {
    const y = top + distance * step / 4
    await handle.dispatchEvent('touchmove', { touches: touch(y), changedTouches: touch(y), targetTouches: touch(y) })
  }
  await handle.dispatchEvent('touchend', { touches: [], changedTouches: touch(top + distance), targetTouches: [] })
}
