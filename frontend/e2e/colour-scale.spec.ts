// The colour scale in the map's corner: the levels of the quantity shown on their colours, following the
// switch to Lden, clear of every control on a desktop and a phone, the popup open too, and a way to the
// colours' section of The noise map.
import { expect, test, type Locator, type Page } from '@playwright/test'
import { paletteStops } from '../src/lib/heatmap-palette'
import type { Metric } from '../src/lib/hm3-decoder'
import { popupUpdate } from './answers'
import { PHONE, POINT, canvasCenter, endPopup, installHermeticMap, mapUrl, popupRequests, sendPopupLine } from './support'

const DESKTOP = { viewport: { width: 1440, height: 900 } }
const UNIT: Record<Metric, string> = { nden: 'sone', lden: 'dB Lden' }
const SECTION: Record<Metric, string> = { nden: 'colours', lden: 'lden' }

/** The scale draws the palette's levels on their colours over white, in the quantity's unit, says
 *  them to a screen reader by the colours' names, and links to their section. */
async function expectScale(page: Page, metric: Metric) {
  const scale = page.getByTestId('colour-scale')
  const stops = paletteStops(metric)
  await expect(scale).toBeVisible()
  const [quiet, levels, unit] = await scale.locator(':scope > [aria-hidden="true"]').all()
  await expect(quiet).toHaveText('quiet')
  await expect(levels.locator('span')).toHaveText(stops.map(stop => String(stop.level)))
  await expect(unit).toHaveText(UNIT[metric])
  const gradient = await levels.evaluate(element => getComputedStyle(element).backgroundImage)
  for (const stop of stops) expect(gradient).toContain(`rgb(${stop.rgb.join(', ')})`)
  await expect(scale).toHaveAccessibleName(`Colour scale in ${UNIT[metric]}: ${stops[0].name} (quiet) under ${stops[0].level}, ${
    stops.slice(1).map(stop => `${stop.name} ${stop.level}`).join(', ')} and more`)
  await expect(scale).toHaveAttribute('href', `/about/the-noise-map#${SECTION[metric]}`)
  await expect(scale).toBeInViewport({ ratio: 1 })
}

/** The scale shares no pixel with the search, the cards and sheets, the corner's controls or the credit. */
async function expectClear(page: Page) {
  const others: Locator[] = [
    page.locator('.map-top-bar'),
    page.locator('.map-card-column > *'),
    page.getByTestId('layers-scroll').locator('..'),
    page.getByTestId('mobile-detail-sheet'),
    page.locator('.maplibregl-ctrl-bottom-left .maplibregl-ctrl'),
    page.getByRole('button', { name: /^(Standard|Terrain|Satellite|Show my location|Toggle layers panel)$/ }),
    page.getByRole('link', { name: 'About quietmap.org' }),
    page.locator('.maplibregl-ctrl-attrib'),
  ]
  const scale = (await page.getByTestId('colour-scale').boundingBox())!
  for (const other of others) {
    for (const element of await other.filter({ visible: true }).all()) {
      const box = (await element.boundingBox())!
      const apart = scale.x + scale.width <= box.x || box.x + box.width <= scale.x
        || scale.y + scale.height <= box.y || box.y + box.height <= scale.y
      expect(apart, `the scale ${JSON.stringify(scale)} beside ${other} ${JSON.stringify(box)}`).toBe(true)
    }
  }
}

for (const phone of [false, true]) test.describe(phone ? 'phone' : 'desktop', () => {
  test.use(phone ? PHONE : DESKTOP)

  test('the map names its colours in the quantity shown, clear of every control, and opens their section', async ({ page }) => {
    await installHermeticMap(page, POINT)
    await page.route('**/World_Imagery/MapServer/tile/**', route => route.fulfill({ status: 204 }))
    const button = (name: string) => page.getByRole('button', { name, exact: true }).filter({ visible: true })
    await page.goto(mapUrl(POINT))
    await expectScale(page, 'nden')
    await expectClear(page)

    // Lden, as a visitor chooses it under Advanced in the layers; on a phone the scale stands over the
    // layers' sheet.
    if (phone) await button('Toggle layers panel').click()
    await button('Advanced').click()
    await page.getByTestId('metric-lden').filter({ visible: true }).click()
    await expectScale(page, 'lden')
    await expectClear(page)
    if (phone) await button('Drag to close').click()

    // The satellite map keeps Esri's long credit in sight.
    await button('Satellite').click()
    await expect(page.locator('.maplibregl-ctrl-attrib')).toContainText('Powered by Esri')
    await expectClear(page)

    // A place opened: its card, or on a phone its sheet, with the scale over it.
    const { x, y } = await canvasCenter(page)
    if (phone) await page.touchscreen.tap(x, y)
    else await page.mouse.click(x, y)
    await expect.poll(() => popupRequests(page)).toHaveLength(1)
    const [at] = await popupRequests(page)
    await sendPopupLine(page, popupUpdate(1, false, at.lat, at.lng, 60))
    await endPopup(page)
    await expect(page.getByTestId('detail-popup').filter({ visible: true })).toBeVisible()
    await expectScale(page, 'lden')
    await expectClear(page)

    await page.getByTestId('colour-scale').click()
    await expect(page).toHaveURL(/\/about\/the-noise-map#lden$/)
    await expect(page.getByRole('heading', { name: 'Lden', exact: true })).toBeInViewport()
  })
})

test.describe('a phone held across', () => {
  test.use({ ...PHONE, viewport: { width: 667, height: 280 } })

  test('the layers\' sheet never lifts the scale into the search field', async ({ page }) => {
    await installHermeticMap(page, POINT)
    await page.goto(mapUrl(POINT))
    await page.getByRole('button', { name: 'Toggle layers panel', exact: true }).filter({ visible: true }).click()
    await expect(page.getByTestId('layers-scroll')).toBeVisible()
    const scale = (await page.getByTestId('colour-scale').boundingBox())!
    const search = (await page.locator('.map-top-bar').boundingBox())!
    expect(scale.y, `the scale ${JSON.stringify(scale)} under the search ${JSON.stringify(search)}`)
      .toBeGreaterThanOrEqual(search.y + search.height)
  })

  test('without a noise layer on, the map shows no scale', async ({ page }) => {
    await installHermeticMap(page, POINT)
    await page.goto(mapUrl(POINT, ''))
    await expect(page.locator('.maplibregl-canvas')).toBeVisible()
    await expect(page.getByTestId('colour-scale')).toHaveCount(0)
  })
})
