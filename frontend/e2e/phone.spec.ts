// A phone's way through the map in a real browser, without a backend: the popup's sheet, the base
// map's credits, the control row with the ⓘ to the About pages and the layers panel, the locate
// button, the open place under the search field and the history of places opened in its list.
import { expect, test, type Locator, type Page } from '@playwright/test'
import { FIXTURE_FLIGHTS, popupUpdate, withAircraft } from './answers'
import {
  PHONE,
  POINT,
  SOURCE_DB,
  TILE_Z,
  afterPaint,
  canvasCenter,
  installHermeticMap,
  mapUrl,
  popupRequests,
  openPoint,
  sendPopupLine,
  swipeDown,
} from './support'

test.use(PHONE)

/** The phone's position as a phone gives it: a new watch is answered at once with where the phone was
 *  last found (Chromium gives its emulated position only to the watches open when it is set), every
 *  answer waits while `held` is a list (from the page's start when `heldFromStart`), `fail(code)` gives
 *  the open watches an error, and `watching` counts the watches open. */
async function emulatePhonePosition(page: Page, { heldFromStart = false, silentWatch = 0 } = {}) {
  await page.addInitScript(({ heldFromStart, silentWatch }) => {
    const geolocation = navigator.geolocation
    const watch = geolocation.watchPosition.bind(geolocation)
    const clearWatch = geolocation.clearWatch.bind(geolocation)
    const failures = new Map<number, PositionErrorCallback>()
    const phone = window as unknown as {
      held: (() => void)[] | null, answered: number, last: GeolocationPosition | null, fail: (code: number) => void, watching: number
    }
    phone.held = heldFromStart ? [] : null
    phone.watching = 0
    phone.answered = 0
    phone.last = null
    phone.fail = code => failures.forEach(failed => failed({ code, message: 'emulated', PERMISSION_DENIED: 1, POSITION_UNAVAILABLE: 2, TIMEOUT: 3 } as GeolocationPositionError))
    let watches = 0
    geolocation.watchPosition = (answer, failed, options) => {
      // The watch numbered `silentWatch` (from 1) never answers, as a control whose position never comes.
      if (++watches === silentWatch) return watch(() => {}, () => {}, options)
      const give = (position: GeolocationPosition) => {
        const deliver = () => { phone.answered++; answer(position) }
        if (phone.held) phone.held.push(deliver)
        else deliver()
      }
      const last = phone.last
      if (last) setTimeout(() => give(last))
      const id = watch(position => { phone.last = position; give(position) }, failed, options)
      if (failed) failures.set(id, failed)
      phone.watching++
      return id
    }
    geolocation.clearWatch = id => {
      failures.delete(id)
      phone.watching--
      clearWatch(id)
    }
  }, { heldFromStart, silentWatch })
}
const watching = (page: Page) => page.evaluate(() => (window as unknown as { watching: number }).watching)
const holdPositions = (page: Page) => page.evaluate(() => { (window as unknown as { held: (() => void)[] }).held = [] })
const releasePositions = (page: Page) => page.evaluate(() => {
  const phone = window as unknown as { held: (() => void)[] | null }
  const held = phone.held ?? []
  phone.held = null
  held.forEach(answer => answer())
})

test('map tap opens the real mobile sheet and layer controls', async ({ page }) => {
  await installHermeticMap(page, POINT)
  const tilePath = `/api/tiles/b1/road/${TILE_Z}/${POINT.tx}/${POINT.ty}.bin`
  const tileLoaded = page.waitForResponse(response =>
    new URL(response.url()).pathname === tilePath && response.status() === 200,
  )
  await page.goto(mapUrl(POINT))
  await tileLoaded
  const { x, y } = await canvasCenter(page)
  // Below the centre, where the opened sheet will lie.
  await page.touchscreen.tap(x, y + 150)
  await expect.poll(() => popupRequests(page)).toHaveLength(1)
  const [tapped] = await popupRequests(page)
  const sheet = page.getByTestId('mobile-detail-sheet')
  await expect(sheet).toBeVisible()
  await expect(sheet.getByTestId('detail-popup-skeleton')).toBeVisible()

  await sendPopupLine(page, withAircraft(popupUpdate(1, false, tapped.lat, tapped.lng, SOURCE_DB), FIXTURE_FLIGHTS))
  await expect(sheet.getByTestId('lden')).toHaveText(`${SOURCE_DB.toFixed(1)} dB Lden`)
  // The sheet reaches the screen's edge, nothing under it; the basemap's required credit stays in sight
  // in the map's corner, on the sheet's top edge.
  const credits = page.locator('.maplibregl-ctrl-attrib')
  const box = async (element: typeof credits) => (await element.boundingBox())!
  await expect(credits).toContainText('OpenStreetMap contributors')
  const viewport = page.viewportSize()!
  expect((await box(sheet)).y + (await box(sheet)).height).toBeCloseTo(viewport.height, 0)
  await expect.poll(async () => Math.round((await box(credits)).y + (await box(credits)).height)).toBe(Math.round((await box(sheet)).y))
  await expect(credits).toBeInViewport({ ratio: 1 })
  // The sheet would cover the tapped point: the map moves it up, the view's centre south of it. A
  // finger leaves no hover readout beside the popup.
  const viewLat = () => page.evaluate(() => Number(new URLSearchParams(location.hash.slice(1)).get('lat')))
  await expect.poll(viewLat).toBeLessThan(tapped.lat)
  await expect(page.getByTestId('heatmap-hover')).toHaveCount(0)
  // The loudest flights fit the phone: the whole table is on screen, nothing clipped or scrolled.
  await sheet.getByRole('button', { name: /^Aircraft/ }).tap()
  const flights = sheet.getByRole('table', { name: 'Loudest flights' })
  await expect(flights.locator('tbody tr')).toHaveCount(2)
  await expect(flights).toBeInViewport({ ratio: 1 })
  // The handle is the sheet's only control: a swipe down on it closes the sheet.
  await expect(sheet.getByRole('button', { name: 'Share this place' })).toHaveCount(0)
  await swipeDown(sheet.getByRole('button', { name: /^(Collapse|Expand)$/ }))
  await expect(sheet).toHaveCount(0)

  // A detail sheet deliberately covers the layers button. Start a clean map
  // view instead of force-clicking through it (which no user can do). A
  // changed, ignored query string forces a new document; a hash-only goto
  // would keep the existing React instance and its open sheet.
  const reopenedTileLoaded = page.waitForResponse(response =>
    new URL(response.url()).pathname === tilePath && response.status() === 200,
  )
  await page.goto(`/?e2e=layers${mapUrl(POINT).slice(1)}`)
  await reopenedTileLoaded
  await afterPaint(page)
  // The credits stay after a touch of the map; the ⓘ named About, a button of the row beside the layers button,
  // leads to the About pages (an ⓘ alone was not pressed, the owner 14 December 2026); the layers' sheet leaves
  // the credits in sight too.
  await page.locator('.maplibregl-canvas-container').dispatchEvent('pointerdown')
  await expect(credits).toBeInViewport({ ratio: 1 })
  const info = page.getByRole('link', { name: 'About quietmap.org' })
  await expect(info).toHaveAttribute('href', '/about')
  await expect(info).toHaveText('About')
  await expect(info.getByText('About')).toBeInViewport({ ratio: 1 })
  await page.screenshot({ path: test.info().outputPath('phone-about-button.png') })
  const layersButton = page.getByRole('button', { name: 'Toggle layers panel' })
  expect((await box(info)).y + (await box(info)).height).toBeCloseTo((await box(layersButton)).y + (await box(layersButton)).height, 0)
  await layersButton.tap()
  const panel = page.locator('[data-testid="layers-panel"]:visible')
  await expect(panel).toBeVisible()
  const layersSheet = page.getByRole('button', { name: 'Drag to close', exact: true }).locator('..')
  expect((await box(layersSheet)).y + (await box(layersSheet)).height).toBeCloseTo(viewport.height, 0)
  await expect.poll(async () => Math.round((await box(credits)).y + (await box(credits)).height)).toBe(Math.round((await box(layersSheet)).y))
  // Each switch turns its own layer over.
  const road = panel.getByTestId('layer-road')
  const rail = panel.getByTestId('layer-railway')
  await expect(road).toHaveAttribute('aria-pressed', 'true')
  await expect(rail).toHaveAttribute('aria-pressed', 'false')
  await rail.tap()
  await expect(rail).toHaveAttribute('aria-pressed', 'true')
  await expect(road).toHaveAttribute('aria-pressed', 'true')
  await road.tap()
  await expect(road).toHaveAttribute('aria-pressed', 'false')
  await expect(rail).toHaveAttribute('aria-pressed', 'true')
  // A data layer on shows its legend: the renderer's colours and what they stand for.
  await page.route('**/api/raster/**', route => route.fulfill({ status: 204 }))
  await page.getByRole('button', { name: 'Advanced' }).filter({ visible: true }).tap()
  await page.getByTestId('data-layer-traffic').filter({ visible: true }).tap()
  const legend = page.getByTestId('legend-traffic').filter({ visible: true })
  await expect(legend).toContainText('15,000 a day')
  await expect(legend).toContainText('estimated by class')
})

test('the locate button opens the popup where the visitor stands, again from a map moved away', async ({ page, context }) => {
  await emulatePhonePosition(page)
  await context.grantPermissions(['geolocation'])
  await context.setGeolocation({ latitude: POINT.lat, longitude: POINT.lng, accuracy: 10 })
  await installHermeticMap(page, POINT)
  await page.goto(mapUrl(POINT, 'road', TILE_Z - 2))
  await canvasCenter(page)
  await page.getByRole('button', { name: 'Show my location' }).tap()
  const here = { lat: POINT.lat, lng: POINT.lng }
  await expect.poll(() => popupRequests(page)).toEqual([here])
  const sheet = page.getByTestId('mobile-detail-sheet')
  await expect(sheet).toBeVisible()
  // A map moved off the visitor stops following them: a press takes the map back to the last
  // position found and opens its popup again.
  await swipeDown(sheet.getByRole('button', { name: /^(Collapse|Expand)$/ }))
  const { x, y } = await canvasCenter(page)
  await page.mouse.move(x, y)
  await page.mouse.down()
  await page.mouse.move(x, y - 150, { steps: 5 })
  await page.mouse.up()
  await page.getByRole('button', { name: 'Show my location' }).tap()
  await expect.poll(() => popupRequests(page)).toEqual([here, here])
  await expect(sheet).toBeVisible()
})

test('a locate press takes the map to the place it opens, though the control never gets a position', async ({ page, context }) => {
  // The press's own watch comes first, the control's second.
  await emulatePhonePosition(page, { silentWatch: 2 })
  await context.grantPermissions(['geolocation'])
  await context.setGeolocation({ latitude: POINT.lat, longitude: POINT.lng, accuracy: 8 })
  await installHermeticMap(page, POINT)
  await page.goto(`/#lat=${POINT.lat + 0.3}&lng=${POINT.lng + 0.3}&z=8&panel=none`)
  await canvasCenter(page)
  await page.getByRole('button', { name: 'Show my location' }).tap()
  await expect.poll(() => popupRequests(page)).toEqual([{ lat: POINT.lat, lng: POINT.lng }])
  const view = () => page.evaluate(() => Object.fromEntries(new URLSearchParams(location.hash.slice(1))))
  await expect.poll(async () => Number((await view()).z), { timeout: 10_000 }).toBeGreaterThanOrEqual(14)
  const { lat, lng } = await view()
  expect(Math.abs(Number(lat) - POINT.lat)).toBeLessThan(0.01)
  expect(Math.abs(Number(lng) - POINT.lng)).toBeLessThan(0.01)
})

test('a locate press opens one place, where the phone stands to within 30 m, and none over a place opened since', async ({ page, context }) => {
  await emulatePhonePosition(page)
  const answered = () => page.evaluate(() => (window as unknown as { answered: number }).answered)
  await context.grantPermissions(['geolocation'])
  await installHermeticMap(page, POINT)
  // The 20 s the phone is given for a better position pass on the page's clock.
  await page.clock.install()
  const here = { lat: POINT.lat, lng: POINT.lng }
  const dot = page.locator('.maplibregl-user-location-dot')
  let documents = 0
  const press = async (position: { latitude: number, longitude: number, accuracy: number }, held = false) => {
    await context.setGeolocation(position)
    await page.goto(`/?locate=${++documents}${mapUrl(POINT, 'road', TILE_Z - 2).slice(1)}`)
    await canvasCenter(page)
    if (held) await holdPositions(page)
    await page.getByRole('button', { name: 'Show my location' }).tap()
  }

  // The phone answers after the visitor opened a shared place by its address: that place stays.
  await press({ latitude: here.lat, longitude: here.lng, accuracy: 8 }, true)
  const shared = { lat: POINT.lat + 0.002, lng: POINT.lng }
  await page.goto(`/?locate=${documents}#lat=${shared.lat}&lng=${shared.lng}&z=${TILE_Z}&d=${shared.lat},${shared.lng}&bm=terrain&ro=road`)
  await expect.poll(() => popupRequests(page)).toEqual([shared])
  await releasePositions(page)
  await expect(dot).toBeVisible()
  await page.waitForTimeout(500)
  expect(await popupRequests(page)).toEqual([shared])

  // A first position known to 1 km, 650 m off as a phone's Wi-Fi or cell fix can be, opens no place,
  // nor does it once the phone's 20 s for a better one have passed.
  await press({ latitude: here.lat, longitude: here.lng + 650 / (111_320 * Math.cos(here.lat * Math.PI / 180)), accuracy: 1000 })
  await expect(dot).toBeVisible()
  await page.clock.fastForward(20_000)
  await page.waitForTimeout(500)
  expect(await popupRequests(page)).toEqual([])

  // A position known to 8 m opens its place at once, and only once: the phone's next position opens
  // none.
  await press({ latitude: here.lat, longitude: here.lng, accuracy: 8 })
  await expect.poll(() => popupRequests(page)).toEqual([here])
  const answers = await answered()
  await context.setGeolocation({ latitude: here.lat + 0.0005, longitude: here.lng, accuracy: 8 })
  await expect.poll(answered).toBeGreaterThan(answers)
  await page.waitForTimeout(500)
  expect(await popupRequests(page)).toEqual([here])
})

test('a locate press waits out an error of a phone with no position yet, and opens the place at its fix', async ({ page, context }) => {
  await emulatePhonePosition(page)
  await context.grantPermissions(['geolocation'])
  await context.setGeolocation({ latitude: POINT.lat, longitude: POINT.lng, accuracy: 8 })
  await installHermeticMap(page, POINT)
  await page.goto(mapUrl(POINT, 'road', TILE_Z - 2))
  await canvasCenter(page)
  await holdPositions(page)
  await page.getByRole('button', { name: 'Show my location' }).tap()
  // POSITION_UNAVAILABLE: the control keeps its watch, and the phone's fix comes after it.
  await page.evaluate(() => (window as unknown as { fail: (code: number) => void }).fail(2))
  await releasePositions(page)
  await expect.poll(() => popupRequests(page)).toEqual([{ lat: POINT.lat, lng: POINT.lng }])
})

test('a locate press waits out a resize of the map, as when the phone turns, and opens the place at its fix', async ({ page, context }) => {
  await emulatePhonePosition(page)
  await context.grantPermissions(['geolocation'])
  await context.setGeolocation({ latitude: POINT.lat, longitude: POINT.lng, accuracy: 8 })
  await installHermeticMap(page, POINT)
  await page.goto(mapUrl(POINT, 'road', TILE_Z - 2))
  const { canvas } = await canvasCenter(page)
  await holdPositions(page)
  await page.getByRole('button', { name: 'Show my location' }).tap()
  await page.setViewportSize({ width: 390, height: 700 })
  await expect.poll(() => canvas.evaluate(element => (element as HTMLCanvasElement).style.height)).toBe('700px')
  await releasePositions(page)
  await expect.poll(() => popupRequests(page)).toEqual([{ lat: POINT.lat, lng: POINT.lng }])
})

test('a locate press while the installed map still finds the phone opens the place found once, ready to record', async ({ page, context }) => {
  await emulatePhonePosition(page, { heldFromStart: true })
  await context.grantPermissions(['geolocation'])
  await context.setGeolocation({ latitude: POINT.lat, longitude: POINT.lng, accuracy: 8 })
  await installHermeticMap(page, POINT)
  await page.goto(`/?record${mapUrl(POINT, 'road', TILE_Z - 2).slice(1)}`)
  await canvasCenter(page)
  await expect.poll(() => watching(page)).toBe(1)
  await page.getByRole('button', { name: 'Show my location' }).tap()
  await releasePositions(page)
  await expect.poll(() => popupRequests(page)).toEqual([{ lat: POINT.lat, lng: POINT.lng }])
  await expect(page.getByTestId('open-place').getByRole('button', { name: 'Record the sound here' })).toBeVisible()
  await expect(page.getByTestId('record-here')).toHaveCount(0)
})

test('the visitor opening a place while the installed map finds the phone stops its asking the phone', async ({ page, context }) => {
  await emulatePhonePosition(page, { heldFromStart: true })
  await context.grantPermissions(['geolocation'])
  await context.setGeolocation({ latitude: POINT.lat, longitude: POINT.lng, accuracy: 8 })
  await installHermeticMap(page, POINT)
  await page.goto(`/?record${mapUrl(POINT, 'road', TILE_Z - 2).slice(1)}`)
  const { x, y } = await canvasCenter(page)
  await expect.poll(() => watching(page)).toBe(1)
  await page.touchscreen.tap(x, y + 120)
  await expect.poll(() => popupRequests(page)).toHaveLength(1)
  await expect.poll(() => watching(page)).toBe(0)
})

test('the open place stands under the search field, renamed there; the search lists the places opened, the last first', async ({ page }) => {
  await installHermeticMap(page, POINT)
  const row = page.getByTestId('open-place')
  const field = row.getByTestId('place-title')
  const options = page.getByRole('option')
  const tapAt = async (dx: number, dy: number) => {
    const { x, y } = await canvasCenter(page)
    await page.touchscreen.tap(x + dx, y + dy)
  }
  const rename = async (name: string) => {
    await field.tap()
    await field.fill(name)
    await page.keyboard.press('Enter')
    await expect(field).toHaveValue(name)
  }
  await openPoint(page)
  // The geocoded name stands under the search field as the field that renames it, in a size a phone
  // does not zoom into: a tap puts the caret into the name as written, to add to it. Escape leaves it
  // as it was, Enter keeps what was typed.
  await expect(field).toHaveValue('E2E fixture')
  expect(await field.evaluate(input => getComputedStyle(input).fontSize)).toBe('16px')
  await field.tap()
  await expect(field).toBeFocused()
  await page.keyboard.press('End')
  await page.keyboard.type(' discarded')
  await expect(field).toHaveValue('E2E fixture discarded')
  await page.keyboard.press('Escape')
  await expect(field).not.toBeFocused()
  await expect(field).toHaveValue('E2E fixture')
  await rename('Above the house')

  // A second place, named too, then the first again from the list (by the keys, flown in to the
  // search's zoom), then a third by a tap: the third first (opened last), the first, the second.
  await tapAt(0, -200)
  await expect.poll(() => popupRequests(page)).toHaveLength(2)
  await rename('Bus stop')
  await page.getByRole('combobox').tap()
  await expect(options).toHaveCount(2)
  await expect(options.nth(0)).toContainText('Bus stop')
  await page.keyboard.press('ArrowDown')
  await page.keyboard.press('ArrowDown')
  await page.keyboard.press('Enter')
  await expect.poll(() => popupRequests(page)).toHaveLength(3)
  await expect(options).toHaveCount(0)
  await expect(field).toHaveValue('Above the house')
  await expect(page).toHaveURL(url => Number(new URLSearchParams(url.hash.slice(1)).get('z')) === 14)
  await tapAt(-60, -220)
  await expect.poll(() => popupRequests(page)).toHaveLength(4)
  const search = page.getByRole('combobox')
  await search.tap()
  await expect(options).toHaveCount(3)
  await expect(options.nth(0)).toContainText('E2E fixture')
  await expect(options.nth(1)).toContainText('Above the house')
  await expect(options.nth(2)).toContainText('Bus stop')
  // A tap on the map (between the list and the sheet) while the list is open only closes it.
  await tapAt(0, -100)
  await expect(options).toHaveCount(0)
  expect(await popupRequests(page)).toHaveLength(4)
  // Typed, the list names the places of the history it matches, from one letter.
  await search.fill('b')
  await expect(options).toHaveCount(2)
  await search.fill('bus')
  await expect(options).toHaveCount(1)
  // A tap on a row opens its place, its name the field again; the place opened once just before stands
  // second, above the one opened twice (owner 2026-10-30: a place searched once was gone from the top
  // after the next click).
  await options.nth(0).getByRole('button', { name: /^Bus stop/ }).tap()
  await expect.poll(() => popupRequests(page)).toHaveLength(5)
  await expect(field).toHaveValue('Bus stop')
  await search.tap()
  await expect(options).toHaveCount(3)
  await expect(options.nth(0)).toContainText('Bus stop')
  await expect(options.nth(1)).toContainText('E2E fixture')
  await expect(options.nth(2)).toContainText('Above the house')
  // Escape closes the list and brings the open place's row back.
  await page.keyboard.press('Escape')
  await expect(options).toHaveCount(0)
  await expect(field).toHaveValue('Bus stop')
  // From the field the keys forget a place (Shift+Delete).
  await search.fill('')
  await page.keyboard.press('ArrowDown')
  await page.keyboard.press('ArrowDown')
  await page.keyboard.press('ArrowDown')
  await page.keyboard.press('Shift+Delete')
  await expect(options).toHaveCount(2)
  await expect(options.nth(1)).toContainText('E2E fixture')

  // A new document (a changed, ignored query string) and the same point: the name is kept; emptied, it
  // gives the geocoded one back.
  await openPoint(page)
  await expect(field).toHaveValue('Above the house')
  await field.tap()
  await field.fill('')
  await page.keyboard.press('Enter')
  await expect(field).toHaveValue('E2E fixture')
})

test('a name left as it was is not kept, though the geocoded name came while it was being written', async ({ page }) => {
  await installHermeticMap(page, POINT)
  let release = () => {}
  const late = new Promise<void>(resolve => { release = resolve })
  await page.route('**/api/reverse?**', async route => {
    await late
    await route.fulfill({ status: 200, contentType: 'application/json', body: JSON.stringify({ place: 'Late name' }) })
  })
  const row = await openPoint(page)
  const field = row.getByTestId('place-title')
  await field.tap()
  await expect(field).toHaveValue(/^[\d.]+, [\d.]+$/)
  release()
  await expect(field).toHaveAttribute('placeholder', 'Late name')
  await page.keyboard.press('Enter')
  await expect(field).toHaveValue('Late name')
  expect(await page.evaluate(() => JSON.parse(localStorage.getItem('quietmap.place-titles') ?? '[]'))).toEqual([])
})

test('a sheet swiped away twice as it slides closes once: a place tapped meanwhile stays open', async ({ page }) => {
  await installHermeticMap(page, POINT)
  await page.clock.install()
  await page.goto(mapUrl(POINT))
  const { x, y } = await canvasCenter(page)
  await page.touchscreen.tap(x, y)
  const sheet = page.getByTestId('mobile-detail-sheet')
  await expect(sheet).toBeVisible()
  // The page's time held: both swipes and the tap fall within the sheet's slide.
  await page.clock.pauseAt(Date.now() + 1000)
  const handle = sheet.getByRole('button', { name: /^(Collapse|Expand)$/ })
  await swipeDown(handle)
  await swipeDown(handle)
  await page.touchscreen.tap(x, y - 150)
  await expect.poll(() => popupRequests(page)).toHaveLength(2)
  await page.clock.runFor(1000)
  await expect(sheet).toBeVisible()
})

test('a tap on the place\'s sheet as it slides away changes nothing of it: the place closes, the sheet\'s size untouched', async ({ page }) => {
  await installHermeticMap(page, POINT)
  await page.clock.install()
  await page.goto(mapUrl(POINT))
  const { x, y } = await canvasCenter(page)
  await page.touchscreen.tap(x, y)
  const sheet = page.getByTestId('mobile-detail-sheet')
  await expect(sheet).toBeVisible()
  await page.clock.pauseAt(Date.now() + 1000)
  const handle = sheet.getByRole('button', { name: /^(Collapse|Expand)$/ })
  await swipeDown(handle)
  await handle.dispatchEvent('click')
  expect(new URLSearchParams(new URL(page.url()).hash.slice(1)).get('sheet')).toBeNull()
  await page.clock.runFor(1000)
  await expect(sheet).toBeHidden()
  expect(new URLSearchParams(new URL(page.url()).hash.slice(1)).get('d')).toBeNull()
})

test('the layers panel closed by its handle as the account opens leaves the account open', async ({ page }) => {
  await installHermeticMap(page, POINT)
  await page.route('**/api/me', route => route.fulfill({ status: 401, contentType: 'application/json', body: '{"error":"Not signed in"}' }))
  await page.clock.install()
  await page.goto(mapUrl(POINT))
  await canvasCenter(page)
  await page.getByRole('button', { name: 'Toggle layers panel' }).tap()
  const handle = page.getByRole('button', { name: 'Drag to close' })
  await expect(handle).toBeVisible()
  // The page's time held: the account opens within the panel's slide out. Taps by where the control
  // stands: a held page's frames never come for a locator's own checks.
  await page.clock.pauseAt(Date.now() + 1000)
  const tapOn = async (control: Locator) => {
    const box = (await control.boundingBox())!
    await page.touchscreen.tap(box.x + box.width / 2, box.y + box.height / 2)
  }
  await tapOn(handle)
  await tapOn(page.getByTestId('account').getByRole('button', { name: 'Sign in' }))
  await page.clock.runFor(1000)
  expect(new URLSearchParams(new URL(page.url()).hash.slice(1)).get('panel')).toBe('account')
})
