// A page that fails to draw, in a real browser: a page left open while the map was updated asks for a
// part the update removed (the detailed calculation's). Instead of an empty page the visitor reads that
// something went wrong and can reload, the error goes to the map's server, and the reload opens the same
// place with what was open. A take running at that moment ends and is kept in the browser before a Reload
// tapped at once goes, however slow the browser's storage; one the browser cannot keep is offered as a
// file first.
import { readFileSync } from 'node:fs'
import { expect, test, type Page } from '@playwright/test'
import { popupUpdate } from './answers'
import { signedInMap, wavOf } from './media-server'
import {
  FIXTURE_DB, PHONE, POINT, canvasCenter, endPopup, expectFiled, installHermeticMap, mapUrl, microphone, openPoint, pngCenterPixel, popupRequests, recording, sendPopupLine,
  startRecording, stop,
} from './support'

/** The detailed calculation's part, which a map updated since the page opened no longer has. */
const REMOVED_PART = '**/assets/CalculationDetails-*.js'

/** The reports of what failed that the page sends to the map's server. */
async function errorReports(page: Page) {
  const reports: { message: string, stack: string, page: string }[] = []
  await page.route('**/api/error-report', route => {
    reports.push(route.request().postDataJSON())
    return route.fulfill({ status: 204 })
  })
  return reports
}

/** A signed-in phone recording at the open place when the page fails: the take has run a second when
 *  the detailed calculation's part is found gone. */
async function failWhileRecording(page: Page) {
  await page.route(REMOVED_PART, route => route.fulfill({ status: 404 }))
  await openPoint(page)
  await expect.poll(() => popupRequests(page)).toHaveLength(1)
  const [tapped] = await popupRequests(page)
  await sendPopupLine(page, popupUpdate(1, false, tapped.lat, tapped.lng, FIXTURE_DB))
  await microphone(page).tap()
  await expect(recording(page)).toHaveText('0:01')
  await page.getByTestId('mobile-detail-sheet').getByTestId('calculation-toggle').tap()
}

test('desktop: a part the map no longer has shows a message and a reload, which opens the same place', async ({ page }) => {
  await installHermeticMap(page, POINT)
  const reports = await errorReports(page)
  await page.route(REMOVED_PART, route => route.fulfill({ status: 404 }))
  await page.goto(mapUrl(POINT))
  const { x, y } = await canvasCenter(page)
  await page.mouse.click(x, y)
  await expect.poll(() => popupRequests(page)).toHaveLength(1)
  await sendPopupLine(page, popupUpdate(1, false, POINT.lat, POINT.lng, FIXTURE_DB))
  await page.locator('[data-testid="calculation-toggle"]:visible').click()

  await expect(page.getByRole('heading', { name: 'Something went wrong.' })).toBeVisible()
  const reload = page.getByRole('button', { name: 'Reload' })
  await expect(reload).toBeVisible()
  await page.screenshot({ path: test.info().outputPath('failure-desktop.png') })
  await expect.poll(() => reports.length).toBe(1)
  expect(reports[0].message).toContain('CalculationDetails')
  expect(reports[0].stack).not.toBe('')
  expect(reports[0].page).toBe('/')

  // The reload loads the map as it is now at the same address: the place, its calculation open.
  await page.unroute(REMOVED_PART)
  await reload.click()
  await expect.poll(() => popupRequests(page)).toHaveLength(1)
  await sendPopupLine(page, popupUpdate(1, false, POINT.lat, POINT.lng, FIXTURE_DB))
  await expect(page.locator('[data-testid="calculation"]:visible')).toBeVisible()
})

test('desktop: losing WebGL context or the optional RTL script does not break the page', async ({ page }) => {
  await installHermeticMap(page, POINT)
  const reports = await errorReports(page)
  const pageErrors: string[] = []
  page.on('pageerror', err => pageErrors.push(err.message))
  let rtlRequests = 0
  await page.route('**/assets/mapbox-gl-rtl-text*.js', route => {
    rtlRequests++
    return route.abort('failed')
  })
  const stayRequests: string[] = []
  await page.route('**/api/stay?**', route => {
    stayRequests.push(route.request().url())
    return route.fulfill({
      status: 200,
      contentType: 'application/json',
      body: JSON.stringify({ listings: [], nights: 2, currency: 'EUR', expiresIn: 3300, failure: null }),
    })
  })
  // Distinct 1x1 PNGs so Forest visually tints the centre green while Elevation stays transparent
  // over the heatmap: turning Forest off during context loss must restore the untinted heatmap pixel.
  const transparentPng = Buffer.from(
    'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNkYAAAAAYAAjCB0C8AAAAASUVORK5CYII=',
    'base64',
  )
  const greenPng = Buffer.from(
    'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==',
    'base64',
  )
  const rasterRequests: string[] = []
  await page.route('**/api/raster/**', route => {
    const url = route.request().url()
    rasterRequests.push(url)
    return route.fulfill({
      status: 200,
      contentType: 'image/png',
      body: url.includes('/api/raster/forest/') ? greenPng : transparentPng,
    })
  })
  await page.goto(`${mapUrl(POINT)}&data=elevation,forest`)
  // Mount StayLayer so its layer-filtered hover listeners are also active during context loss.
  await page.getByRole('button', { name: 'Places to stay' }).click()
  await expect.poll(() => stayRequests.length).toBeGreaterThanOrEqual(1)
  await expect.poll(() => rasterRequests.some(u => u.includes('/api/raster/forest/'))).toBe(true)
  const canvas = page.locator('.maplibregl-canvas')
  const { x, y } = await canvasCenter(page)
  // Wait for the green Forest data layer to render over the map centre before losing context.
  await expect.poll(async () => {
    const px = await pngCenterPixel(page, await canvas.screenshot())
    return px[1] > 100 && px[1] > px[0]
  }).toBe(true)
  await expect.poll(() => rtlRequests).toBeGreaterThanOrEqual(1)
  // Lose the real WebGL context and wait for MapLibre's webglcontextlost handler to run.
  await page.evaluate(() => new Promise<void>((resolve, reject) => {
    const el = document.querySelector<HTMLCanvasElement>('.maplibregl-canvas')
    const gl = el?.getContext('webgl2') ?? el?.getContext('webgl')
    const ext = gl?.getExtension('WEBGL_lose_context')
    if (!el || !ext) return reject(new Error('WEBGL_lose_context unavailable'))
    ;(window as unknown as { __loseGl?: WEBGL_lose_context }).__loseGl = ext
    el.addEventListener('webglcontextlost', () => resolve(), { once: true })
    ext.loseContext()
  }))
  // While map.style is null: toggle Railways twice, turn Forest off (must not resurrect on restore),
  // move pointer over StayLayer, and click away from the centre pixel.
  await page.getByRole('button', { name: 'Railways' }).click()
  await page.getByRole('button', { name: 'Railways' }).click()
  await page.getByRole('button', { name: 'Forest' }).click()
  await page.mouse.move(x + 10, y + 10)
  await page.mouse.click(x + 40, y + 40)
  await expect(page.getByRole('heading', { name: 'Something went wrong.' })).toHaveCount(0)
  expect(reports).toHaveLength(0)
  expect(pageErrors).toEqual([])
  const requestsBeforeRestore = (await popupRequests(page)).length
  const forestCountBeforeRestore = rasterRequests.filter(u => u.includes('/api/raster/forest/')).length
  const elevationCountBeforeRestore = rasterRequests.filter(u => u.includes('/api/raster/elevation/')).length
  // Restore WebGL context and confirm the heatmap (warm brown, not black and not green),
  // active data layers, and clicks recover cleanly while Forest stays off.
  await page.evaluate(() => new Promise<void>((resolve, reject) => {
    const el = document.querySelector<HTMLCanvasElement>('.maplibregl-canvas')
    const ext = (window as unknown as { __loseGl?: WEBGL_lose_context }).__loseGl
    if (!el || !ext) return reject(new Error('WEBGL_lose_context unavailable'))
    el.addEventListener('webglcontextrestored', () => resolve(), { once: true })
    ext.restoreContext()
  }))
  await expect.poll(async () => {
    const px = await pngCenterPixel(page, await canvas.screenshot())
    return px[0] > px[1] && px[1] > px[2] && px[0] > 20
  }).toBe(true)
  await expect.poll(() => rasterRequests.filter(u => u.includes('/api/raster/elevation/')).length)
    .toBeGreaterThan(elevationCountBeforeRestore)
  expect(rasterRequests.filter(u => u.includes('/api/raster/forest/')).length).toBe(forestCountBeforeRestore)
  await page.mouse.click(x, y)
  await expect.poll(async () => (await popupRequests(page)).length).toBeGreaterThan(requestsBeforeRestore)
  await sendPopupLine(page, popupUpdate(1, false, POINT.lat, POINT.lng, FIXTURE_DB))
  await expect(page.getByTestId('open-place')).toBeVisible()
  expect(reports).toHaveLength(0)
  expect(pageErrors).toEqual([])
})

test.describe('phone', () => {
  test.use({ ...PHONE, permissions: ['microphone'], colorScheme: 'dark' })

  test('the details\' code failing to load takes the details only: the take running stays and is filed, and the next place has them', async ({ page }) => {
    const { anonymous } = await signedInMap(page, { signedIn: false })
    // The details' code cannot come, as for a moment offline; then it can.
    let offline = true
    await page.route('**/assets/NoiseDetailContent-*.js', route => offline ? route.abort('failed') : route.continue())
    await page.goto(`${mapUrl(POINT)}&d=${POINT.lat},${POINT.lng}`)
    await expect.poll(() => popupRequests(page)).toHaveLength(1)
    await startRecording(page)
    await sendPopupLine(page, popupUpdate(1, false, POINT.lat, POINT.lng, FIXTURE_DB))
    await endPopup(page)
    const sheet = page.getByTestId('mobile-detail-sheet')
    await expect(sheet.getByText('The details could not be loaded.')).toBeVisible()
    await expect(recording(page)).toBeVisible()
    await stop(page)
    await expectFiled(anonymous, { lat: expect.closeTo(POINT.lat, 5), lng: expect.closeTo(POINT.lng, 5) })
    // Back online, the next place opens in the page loaded again (a browser asks no more for a module it failed
    // to fetch), which gets the details.
    offline = false
    const next = { lat: POINT.lat + 0.001, lng: POINT.lng }
    const loadedAgain = page.waitForEvent('load')
    await page.evaluate(hash => { location.hash = hash }, `${mapUrl(POINT).slice(1)}&d=${next.lat},${next.lng}`)
    await loadedAgain
    await expect.poll(async () => (await popupRequests(page)).at(-1)?.lat).toBeCloseTo(next.lat, 6)
    await sendPopupLine(page, popupUpdate(1, false, next.lat, next.lng, FIXTURE_DB))
    await endPopup(page)
    await expect(sheet.getByRole('button', { name: /^Fixture street/ })).toBeVisible()
  })

  test('a take running when the page fails is kept in the browser before a Reload tapped at once goes; then sent and listed', async ({ page }) => {
    const { sent, reach } = await signedInMap(page, { reachable: false })
    // The browser's storage takes 1.5 s to commit a take, as a phone's may with a minute of one.
    await page.addInitScript(() => {
      const put = IDBObjectStore.prototype.put
      IDBObjectStore.prototype.put = function (this: IDBObjectStore, ...args: Parameters<IDBObjectStore['put']>) {
        const request = put.apply(this, args)
        const until = performance.now() + 1500
        const busy = () => { if (performance.now() < until) this.count().onsuccess = busy }
        busy()
        return request
      }
    })
    await failWhileRecording(page)
    await page.getByRole('button', { name: 'Reload' }).tap()
    await expect(page.getByRole('button', { name: 'Saving your recording…' })).toBeDisabled()
    await page.screenshot({ path: test.info().outputPath('saving-phone-dark.png') })
    reach()
    await page.unroute(REMOVED_PART)
    // The reloaded page finds the take in the browser and sends it: the map has it.
    await expect(page.getByTestId('place-media').getByTestId('media-item')).toHaveCount(1)
    expect(sent.at(-1)!.about.details.ended).toBe('stopped')
    expect(sent.every(each => each.id === sent[0].id)).toBe(true)
    expect(wavOf(sent.at(-1)!.body).length).toBeGreaterThan(44)
  })

  test('a take this browser cannot keep is offered as a file before the page goes', async ({ page }) => {
    await page.addInitScript(() => Object.defineProperty(window, 'indexedDB', { get: () => undefined }))
    const reports = await errorReports(page)
    await signedInMap(page, { reachable: false })
    await failWhileRecording(page)
    const reload = page.getByRole('button', { name: 'Reload' })
    await expect(reload).toBeVisible()
    await page.screenshot({ path: test.info().outputPath('failure-phone-dark.png') })
    await expect.poll(() => reports.length).toBe(1)
    await reload.tap()
    await expect(page.getByText('This browser could not keep what you recorded until the map has it.')).toBeVisible()
    const file = page.getByRole('link', { name: /^quietmap-[0-9T-]+\.flac$/ })
    await page.screenshot({ path: test.info().outputPath('not-kept-phone-dark.png') })
    const [download] = await Promise.all([page.waitForEvent('download'), file.tap()])
    // The take's file is the FLAC the map would have rebuilt its WAV from.
    expect(wavOf(readFileSync(await download.path())).toString('latin1', 0, 4)).toBe('RIFF')
    expect(download.suggestedFilename()).toMatch(/^quietmap-\d{4}-\d\d-\d\dT\d\d-\d\d-\d\d\.flac$/)
    // Offered, the take holds the page no longer: Reload goes.
    await page.unroute(REMOVED_PART)
    await Promise.all([page.waitForEvent('load'), reload.tap()])
    await expect(page.getByTestId('open-place')).toBeVisible()
  })
})
