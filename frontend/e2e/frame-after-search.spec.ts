// A place found by the search field, then its reachable area shown: the whole area is in sight, on a low phone
// window too, where the flight's own padding, kept by the camera, left a frame that added it again no height.
import { expect, test, type Page } from '@playwright/test'
import { areaAnswer, popupUpdate } from './answers'
import { FIXTURE_DB, POINT, installHermeticMap, mapUrl, popupRequests, sendPopupLine } from './support'

/** Where `at` stands on the screen, from the address's view (its centre is that of the padded viewport). */
function onScreen(page: Page, at: { lat: number, lng: number }, width: number, height: number) {
  const view = new URLSearchParams(new URL(page.url()).hash.slice(1))
  const world = 512 * 2 ** Number(view.get('z'))
  const x = (lng: number) => (lng + 180) / 360 * world
  const y = (lat: number) => (1 - Math.log(Math.tan(Math.PI / 4 + lat * Math.PI / 360)) / Math.PI) / 2 * world
  const [top, right, bottom, left] = (view.get('pad') ?? '0,0,0,0').split(',').map(Number)
  const centre = { x: left * width + (width * (1 - left - right)) / 2, y: top * height + (height * (1 - top - bottom)) / 2 }
  return { x: centre.x + x(at.lng) - x(Number(view.get('lng'))), y: centre.y + y(at.lat) - y(Number(view.get('lat'))) }
}

for (const [name, width, height, fontPx] of [
  ['a phone on its side', 667, 375, 16],
  ['a low window in the phone\'s layout (a browser font of 20 px)', 800, 375, 20],
] as const) {
  test(`${name}: a searched place's reachable area is all in sight`, async ({ page }) => {
    await page.setViewportSize({ width, height })
    if (fontPx !== 16) await (await page.context().newCDPSession(page)).send('Page.setFontSizes', { fontSizes: { standard: fontPx } })
    await installHermeticMap(page, POINT)
    await page.route('**/api/isochron?**', route => route.fulfill(areaAnswer(route.request().url())))
    await page.goto(mapUrl(POINT))
    await expect(page.locator('canvas.maplibregl-canvas')).toBeVisible()
    await page.getByRole('combobox').fill(`${POINT.lat}, ${POINT.lng}`)
    await page.getByRole('option').first().click()
    await expect.poll(() => popupRequests(page)).toHaveLength(1)
    await sendPopupLine(page, popupUpdate(1, false, POINT.lat, POINT.lng, FIXTURE_DB))
    // The phone's layout: the place in the bottom sheet.
    await expect(page.getByTestId('mobile-detail-sheet')).toBeVisible()
    const zoomed = new URLSearchParams(new URL(page.url()).hash.slice(1)).get('z')
    await page.getByRole('button', { name: 'Reachable area' }).click()
    await page.getByTestId('open-place').getByTestId('isochron-panel').getByRole('button', { name: 'Show area' }).click()
    await expect.poll(() => new URLSearchParams(new URL(page.url()).hash.slice(1)).get('z')).not.toBe(zoomed)
    // The ring's corners (areaAnswer: 0.01° around the origin).
    for (const corner of [{ lat: POINT.lat - 0.01, lng: POINT.lng - 0.01 }, { lat: POINT.lat + 0.01, lng: POINT.lng + 0.01 }]) {
      const { x, y } = onScreen(page, corner, width, height)
      expect(x >= 0 && x <= width && y >= 0 && y <= height, `${JSON.stringify(corner)} at ${Math.round(x)},${Math.round(y)}`).toBe(true)
    }
  })
}
