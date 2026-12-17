// Where a take is filed, in a real browser with Chromium's fake microphone and position, the server
// mocked. A take made at the place the phone's position opened is filed where the phone stood in the take's
// own time: after a walk with the page left open, by the fix from before a short take, by a later and
// coarser fix against a sharper earlier one, when the take ends by a tap on another place, and after a
// reload. A place the visitor opened by hand keeps its takes, 20 m from the phone's place too, and no late
// fix of a position asked for again replaces it. Without an account the take carries its place alone.
import { expect, test, type Page } from '@playwright/test'
import { ACCOUNT, json, signedInMap } from './media-server'
import { PHONE, POINT, STANDING, canvasCenter, mapUrl, microphone, popupRequests } from './support'

/** `metres` up the road from where the phone stood first. */
const walked = (metres: number, accuracy: number) => ({ latitude: POINT.lat + metres / 111_320, longitude: POINT.lng, accuracy })
const recording = (page: Page) => page.getByTestId('place-media').getByTestId('recording-time')
const stop = (page: Page) => page.getByTestId('place-media').getByRole('button', { name: 'Stop' }).tap()
/** The page has the phone's fix: the next one it is given is a later one. */
const told = (page: Page) => page.waitForTimeout(300)

test.use({ ...PHONE, permissions: ['microphone', 'geolocation'], geolocation: STANDING })

test('a walk with the page left open: a short take is filed by the fix from before it, a longer one by its later, coarser fixes', async ({ page, context }) => {
  test.setTimeout(120_000)
  const { sent } = await signedInMap(page)
  await page.goto('/?record')
  await expect(microphone(page)).toBeVisible()
  // 330 m on, the GPS cold: no fix comes during the two seconds of the take.
  await context.setGeolocation(walked(330, 12))
  await told(page)
  await microphone(page).tap()
  await expect(recording(page)).toHaveText(/^0:0[2-9]$/, { timeout: 15_000 })
  await stop(page)
  // The map opens the place the take was filed at.
  await expect.poll(async () => (await popupRequests(page)).at(-1)?.lat).toBeCloseTo(walked(330, 0).latitude, 5)
  await expect.poll(() => sent.length, { timeout: 60_000 }).toBe(1)
  // A take begun there with a sharp fix, the phone carried 400 m on: fixes to 40 m, then one to 120 m
  // further still, which alone would count too.
  await microphone(page).tap()
  await expect(recording(page)).toHaveText(/^0:0[1-9]$/, { timeout: 15_000 })
  await context.setGeolocation(walked(730, 40))
  await told(page)
  await context.setGeolocation(walked(760, 120))
  await told(page)
  await stop(page)
  await expect.poll(() => sent.length, { timeout: 60_000 }).toBe(2)
  // A take whose only fix is known to 120 m, 400 m from its place: further than that, so the phone stood there.
  await expect.poll(async () => (await popupRequests(page)).at(-1)?.lat).toBeCloseTo(walked(730, 0).latitude, 5)
  await microphone(page).tap()
  await expect(recording(page)).toHaveText(/^0:0[1-9]$/, { timeout: 15_000 })
  await context.setGeolocation(walked(1130, 120))
  await told(page)
  await stop(page)
  await expect.poll(() => sent.length, { timeout: 60_000 }).toBe(3)
  expect(sent.map(each => each.about)).toMatchObject([
    { lat: expect.closeTo(walked(330, 0).latitude, 5), details: { stood: { lat: expect.closeTo(walked(330, 0).latitude, 5), accuracyM: 12 } } },
    { lat: expect.closeTo(walked(730, 0).latitude, 5), details: { stood: { lat: expect.closeTo(walked(730, 0).latitude, 5), accuracyM: 40 } } },
    { lat: expect.closeTo(walked(1130, 0).latitude, 5), details: { stood: { accuracyM: 120 } } },
  ])
})

test('a take ended by a tap on another place is filed where the phone stood, and the map stays at the place tapped', async ({ page, context }) => {
  test.setTimeout(60_000)
  const { sent } = await signedInMap(page)
  await page.goto('/?record')
  await expect(microphone(page)).toBeVisible()
  await context.setGeolocation(walked(200, 8))
  await told(page)
  await microphone(page).tap()
  await expect(recording(page)).toHaveText(/^0:0[2-9]$/, { timeout: 15_000 })
  const { x, y } = await canvasCenter(page)
  await page.touchscreen.tap(x + 100, y - 100)
  await expect.poll(() => sent.length, { timeout: 30_000 }).toBe(1)
  expect(sent[0].about).toMatchObject({ lat: expect.closeTo(walked(200, 0).latitude, 5), details: { ended: 'stopped' } })
  const places = await popupRequests(page)
  expect(places).toHaveLength(2)
  await page.waitForTimeout(1000)
  expect(await popupRequests(page)).toEqual(places)
  expect(new URL(page.url()).hash).toContain(`d=${places[1].lat},${places[1].lng}`)
})

test('a place opened by hand 20 m from the phone\'s keeps its takes, wherever the phone stands', async ({ page, context }) => {
  test.setTimeout(60_000)
  const { sent } = await signedInMap(page)
  await page.goto('/?record')
  await expect(microphone(page)).toBeVisible()
  // The opposite pavement, by its coordinates in the search field.
  const pavement = { lat: Number((POINT.lat + 20 / 111_320).toFixed(6)), lng: Number(POINT.lng.toFixed(6)) }
  await page.getByRole('combobox', { name: 'Search address' }).fill(`${pavement.lat}, ${pavement.lng}`)
  await page.keyboard.press('Enter')
  await expect.poll(async () => (await popupRequests(page)).at(-1)).toMatchObject(pavement)
  await context.setGeolocation(walked(330, 8))
  await told(page)
  await microphone(page).tap()
  await expect(recording(page)).toHaveText(/^0:0[2-9]$/, { timeout: 15_000 })
  await stop(page)
  await expect.poll(() => sent.length, { timeout: 30_000 }).toBe(1)
  expect(sent[0].about).toMatchObject({ ...pavement, details: { stood: { lat: expect.closeTo(walked(330, 0).latitude, 5) } } })
  expect((await popupRequests(page)).at(-1)).toMatchObject(pavement)
})

test('the phone\'s place chosen again from the history is the visitor\'s: its take is filed there', async ({ page, context }) => {
  test.setTimeout(60_000)
  // Signed out, the places opened are this browser's, listed under the search field.
  const { anonymous } = await signedInMap(page, { signedIn: false })
  await page.goto('/?record')
  await expect(microphone(page)).toBeVisible()
  await context.setGeolocation(walked(330, 8))
  await told(page)
  // The same point, by the visitor's hand.
  await page.getByRole('combobox', { name: 'Search address' }).tap()
  await page.getByRole('option').first().tap()
  await expect.poll(async () => (await popupRequests(page)).length).toBe(2)
  await microphone(page).tap()
  await expect(recording(page)).toHaveText(/^0:0[2-9]$/, { timeout: 15_000 })
  await stop(page)
  await expect.poll(() => anonymous.length, { timeout: 30_000 }).toBe(1)
  expect(anonymous[0].about).toMatchObject({ lat: POINT.lat, lng: POINT.lng })
})

test.describe('with the camera flying', () => {
  test.use({ contextOptions: { reducedMotion: 'no-preference' } })

  test('while the map flies to a place chosen from the history, no take begins at the place being left', async ({ page, context }) => {
    test.setTimeout(60_000)
    const { anonymous } = await signedInMap(page, { signedIn: false })
    await page.goto('/?record')
    await expect(microphone(page)).toBeVisible()
    await context.setGeolocation(walked(330, 8))
    await told(page)
    // The phone's place chosen by hand: for the second and a half of the flight its microphone waits.
    await page.getByRole('combobox', { name: 'Search address' }).tap()
    await page.getByRole('option').first().tap()
    await expect(microphone(page)).toBeDisabled()
    await expect(microphone(page)).toBeEnabled()
    await microphone(page).tap()
    await expect(recording(page)).toHaveText(/^0:0[2-9]$/, { timeout: 15_000 })
    await stop(page)
    await expect.poll(() => anonymous.length, { timeout: 30_000 }).toBe(1)
    expect(anonymous[0].about).toMatchObject({ lat: POINT.lat, lng: POINT.lng })
  })
})

test('the phone\'s place named again by a link in the page is the visitor\'s: its take is filed there', async ({ page, context }) => {
  test.setTimeout(60_000)
  const { anonymous } = await signedInMap(page, { signedIn: false })
  await page.goto('/?record')
  await expect(microphone(page)).toBeVisible()
  await context.setGeolocation(walked(330, 8))
  await told(page)
  // The same place at another zoom, as a link in the page or a typed address names it.
  await page.evaluate(() => { window.location.hash = window.location.hash.replace(/([#&]z=)[^&]*/, '$115.5') })
  await expect.poll(() => new URL(page.url()).hash).toContain('z=15.5')
  await microphone(page).tap()
  await expect(recording(page)).toHaveText(/^0:0[2-9]$/, { timeout: 15_000 })
  await stop(page)
  await expect.poll(() => anonymous.length, { timeout: 30_000 }).toBe(1)
  expect(anonymous[0].about).toMatchObject({ lat: POINT.lat, lng: POINT.lng })
})

test.describe('a desktop, whose locate button stays in reach beside an open place', () => {
  test.use({ viewport: { width: 1280, height: 720 }, isMobile: false, hasTouch: false })

  test('a fix that comes after the visitor opened a place by hand, 20 m from the one the position opened, does not replace it', async ({ page }) => {
    // The computer answers every watch when the test says.
    await page.addInitScript(() => {
      const watches = new Map<number, PositionCallback>()
      let asked = 0
      navigator.geolocation.watchPosition = found => {
        watches.set(++asked, found)
        return asked
      }
      navigator.geolocation.clearWatch = watch => void watches.delete(watch)
      Object.assign(window, { positionTold: (latitude: number, longitude: number) => [...watches.values()].forEach(found => found({ coords: { latitude, longitude, accuracy: 8 }, timestamp: Date.now() } as GeolocationPosition)) })
    })
    const positionTold = (latitude: number, longitude: number) => page.evaluate(([lat, lng]) => (window as unknown as { positionTold: (...fix: number[]) => void }).positionTold(lat, lng), [latitude, longitude])
    await signedInMap(page)
    await page.goto(mapUrl(POINT))
    const locate = page.locator('.maplibregl-ctrl-geolocate')
    await locate.click()
    await positionTold(POINT.lat, POINT.lng)
    await expect.poll(() => popupRequests(page)).toEqual([{ lat: POINT.lat, lng: POINT.lng }])
    // Where the place is on the screen: under the position's dot, while the locate button is on.
    const dot = (await page.locator('.maplibregl-user-location-dot').boundingBox())!
    // The locate button put out and pressed again asks anew; before the answer the visitor clicks the
    // opposite pavement, 7 px up the screen: 22 m at the zoom the map opened the place at.
    await locate.click()
    await locate.click()
    await page.mouse.click(dot.x + dot.width / 2, dot.y + dot.height / 2 - 7)
    await expect.poll(async () => (await popupRequests(page)).length).toBe(2)
    const pavement = (await popupRequests(page))[1]
    const metresFromThePlace = (pavement.lat - POINT.lat) * 111_320
    expect(metresFromThePlace).toBeGreaterThan(10)
    expect(metresFromThePlace).toBeLessThan(30)
    await positionTold(POINT.lat + 0.00004, POINT.lng)
    await page.waitForTimeout(1000)
    expect(await popupRequests(page)).toHaveLength(2)
    expect(new URL(page.url()).hash).toContain(`d=${pavement.lat},${pavement.lng}`)
  })
})

test('a page loaded again with the phone\'s place in its address still files a take where the phone stood', async ({ page, context }) => {
  test.setTimeout(60_000)
  const { sent } = await signedInMap(page)
  await page.goto('/?record')
  await expect(microphone(page)).toBeVisible()
  await page.reload()
  // The same page loaded again came to record as before.
  await expect(microphone(page)).toHaveText('Record')
  await context.setGeolocation(walked(330, 8))
  await told(page)
  await microphone(page).tap()
  await expect(recording(page)).toHaveText(/^0:0[2-9]$/, { timeout: 15_000 })
  await stop(page)
  await expect.poll(() => sent.length, { timeout: 30_000 }).toBe(1)
  expect(sent[0].about).toMatchObject({ lat: expect.closeTo(walked(330, 0).latitude, 5) })
})

test('a take made before the session is known keeps where the phone stood, for the account it then goes to', async ({ page }) => {
  test.setTimeout(60_000)
  const { sent } = await signedInMap(page, { signedIn: false })
  let known = false
  await page.route('**/api/me', route => known ? json(route, { email: ACCOUNT, titles: [], recent: [] }) : route.fulfill({ status: 500 }))
  await page.goto('/?record')
  await microphone(page).tap()
  await expect(recording(page)).toHaveText(/^0:0[2-9]$/, { timeout: 15_000 })
  await stop(page)
  known = true
  await page.evaluate(() => window.dispatchEvent(new Event('focus')))
  await expect.poll(() => sent.length, { timeout: 30_000 }).toBe(1)
  expect(sent[0].about.details).toMatchObject({ stood: { lat: expect.closeTo(POINT.lat, 5), accuracyM: STANDING.accuracy } })
})

test('without an account too, a take is filed where the phone stood in its own time, and says no more of the phone', async ({ page, context }) => {
  test.setTimeout(60_000)
  const { anonymous } = await signedInMap(page, { signedIn: false })
  await page.goto('/?record')
  await expect(microphone(page)).toBeVisible()
  // Begun where the map opened, with the phone sure of itself to 8 m; carried 330 m on, sure to 40 m.
  await microphone(page).tap()
  await expect(recording(page)).toHaveText(/^0:0[1-9]$/, { timeout: 15_000 })
  await context.setGeolocation(walked(330, 40))
  await told(page)
  await stop(page)
  await expect.poll(() => anonymous.length, { timeout: 60_000 }).toBe(1)
  expect(anonymous[0].about).toMatchObject({ lat: expect.closeTo(walked(330, 0).latitude, 5), lng: expect.closeTo(POINT.lng, 5) })
  expect(anonymous[0].about).not.toHaveProperty('details')
})
