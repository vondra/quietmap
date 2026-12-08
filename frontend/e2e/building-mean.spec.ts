// Building façade mean, 200 m outdoor surroundings (desktop and 96 px collapsed phone peek),
// opened-row loudest wall, 0-exposed-façade surroundings retention, the most and least exposed
// façades in the level's detail (desktop and phone), and the new API / transition About pages.
import { expect, test, type Locator, type Page } from '@playwright/test'
import { computedPiece, popupUpdate, roadContributor } from './answers'
import type { BuildingAnswer, ExposedFacade } from '../src/types/noise'
import {
  PHONE,
  POINT,
  canvasCenter,
  endPopup,
  installHermeticMap,
  mapUrl,
  popupRequests,
  sendPopupLine,
} from './support'

const SIX_SENSES_BUILDING = {
  id: '011100be0002ec23',
  height_m: 22,
  facade_receivers: 54,
  outline: [],
}

const SIX_SENSES_SURROUNDINGS = {
  radius_m: 200,
  nden_sone: 14.5,
  lden: 68.9,
}

test('desktop: building façade mean, 200 m surroundings, metric switch, loudest wall segments and 0-receiver building', async ({ page }) => {
  await installHermeticMap(page, POINT)
  await page.goto(mapUrl(POINT))
  const { x, y } = await canvasCenter(page)
  await page.mouse.click(x, y)
  await expect.poll(() => popupRequests(page)).toHaveLength(1)

  const road = roadContributor(65.1)
  const buildingUpdate = {
    ...popupUpdate(1, false, POINT.lat, POINT.lng, 65.8, SIX_SENSES_BUILDING),
    loudness: { mean_sone: { day: 12.1, evening: 10.9, night: 7.5 }, nden_sone: 12.5 },
    surroundings: SIX_SENSES_SURROUNDINGS,
    top_contributors: [{ ...road, share: 0.72 }],
    rest_share: 0.28,
  }
  await sendPopupLine(page, buildingUpdate)
  await endPopup(page)

  const popup = page.getByTestId('detail-popup').filter({ visible: true })
  await expect(popup.getByTestId('noise-badge')).toContainText('13')
  await expect(popup.getByTestId('lden')).toHaveText('65.8 dB Lden')
  await expect(popup.getByTestId('surroundings')).toHaveText('Surroundings (200 m): 15 sone')

  // Detailed calculation shows the averaged façade receiver count, not a single loudest wall.
  await popup.getByTestId('calculation-toggle').click()
  const calculation = popup.getByTestId('calculation')
  await expect(calculation).toContainText(/Façades\s*mean of 54 façade points/)

  // Opening a row's Segments names the single wall where that source is loudest.
  await popup.getByRole('button', { name: /Fixture street/ }).click()
  await popup.getByRole('button', { name: /^Segments/ }).click()
  await expect.poll(() => popupRequests(page)).toHaveLength(2)
  const piece = computedPiece(road, 65.1, 14)
  await sendPopupLine(page, {
    ...buildingUpdate,
    pieces: [piece],
    arrival: {
      pieces: 1,
      edges: [{ edge: 'open', share: 1, screening_db: 0 }],
      facade: { bearing_deg: 253, index: 4, receiver: [POINT.lat, POINT.lng - 0.0002] },
    },
  })
  await endPopup(page)
  await expect(popup.getByTestId('segments-facade')).toHaveText('Loudest wall: facing W')

  // Switching to Lden updates the surroundings line from sone to dB.
  await page.getByRole('button', { name: 'Open', exact: true }).click()
  await page.getByRole('button', { name: 'Advanced' }).filter({ visible: true }).click()
  await page.getByTestId('metric-lden').filter({ visible: true }).click()
  await expect(popup.getByTestId('surroundings')).toHaveText('Surroundings (200 m): 68.9 dB')

  // A building with zero exposed façades still displays its 200 m outdoor surroundings.
  await page.mouse.click(x + 40, y - 40)
  await expect.poll(() => popupRequests(page)).toHaveLength(3)
  await sendPopupLine(page, {
    ...popupUpdate(1, false, POINT.lat, POINT.lng, null, {
      id: '011100be0002ffff',
      height_m: 14,
      facade_receivers: 0,
      outline: [],
    }),
    surroundings: SIX_SENSES_SURROUNDINGS,
  })
  await endPopup(page)
  await expect(popup).toContainText('Not assessed — this building has no exposed façade')
  await expect(popup.getByTestId('surroundings')).toHaveText('Surroundings (200 m): 68.9 dB')

  // New public API documentation and noise-map description are reachable.
  await page.goto('/about/api')
  await expect(page.getByRole('heading', { name: 'HTTP API and tiles' })).toBeVisible()
  await expect(page.locator('main')).toContainText('/api/popup')
  const manifest = page.getByRole('link', { name: 'current tile manifest' })
  const published = await manifest.evaluate(async link => (await fetch((link as HTMLAnchorElement).href)).json())
  expect(published.layers.road.file).toBe(`road.${published.build}.pmtiles`)
  await page.goto('/about/the-noise-map')
  await expect(page.locator('main')).toContainText('A building has one colour: the mean of its exposed façades by wall length')
})

test.describe('phone peek', () => {
  test.use(PHONE)

  test('phone: surroundings line stays visible inside the 96 px collapsed peek', async ({ page }) => {
    await installHermeticMap(page, POINT)
    await page.goto(mapUrl(POINT))
    const { x, y } = await canvasCenter(page)
    await page.touchscreen.tap(x, y + 140)
    await expect.poll(() => popupRequests(page)).toHaveLength(1)

    const [tapped] = await popupRequests(page)
    await sendPopupLine(page, {
      ...popupUpdate(1, false, tapped.lat, tapped.lng, 65.8, SIX_SENSES_BUILDING),
      loudness: { mean_sone: { day: 12.1, evening: 10.9, night: 7.5 }, nden_sone: 12.5 },
      surroundings: SIX_SENSES_SURROUNDINGS,
    })
    await endPopup(page)

    const sheet = page.getByTestId('mobile-detail-sheet')
    const surr = sheet.getByTestId('surroundings')
    await expect(surr).toHaveText('Surroundings (200 m): 15 sone')

    // Collapse the sheet to its 96 px peek and verify the surroundings line is not clipped out.
    await sheet.getByRole('button', { name: 'Collapse', exact: true }).tap()
    await expect(sheet.getByRole('button', { name: 'Expand', exact: true })).toBeVisible()
    const scrollBox = await sheet.locator('div.max-h-24').boundingBox()
    const surrBox = await surr.boundingBox()
    expect(scrollBox).not.toBeNull()
    expect(surrBox).not.toBeNull()
    expect(surrBox!.y + surrBox!.height).toBeLessThanOrEqual(scrollBox!.y + scrollBox!.height + 1)
  })
})

/** A façade receiver of `lden`, facing `bearing_deg`. */
function exposedFacade(lden: number, bearing_deg: number, index: number): ExposedFacade {
  return {
    receiver: [POINT.lat, POINT.lng], bearing_deg, index,
    total_lden: lden, total: { ld: lden - 1.5, le: lden - 6, ln: lden - 8, lden },
  }
}

for (const device of ['desktop', 'phone'] as const) {
  test.describe(`${device} façade extremes`, () => {
    if (device === 'phone') test.use(PHONE)

    /** Clicks the map and answers with `building`; returns the popup and its level. */
    async function answerBuilding(page: Page, building: BuildingAnswer) {
      await installHermeticMap(page, POINT)
      await page.goto(mapUrl(POINT))
      const { x, y } = await canvasCenter(page)
      if (device === 'phone') await page.touchscreen.tap(x, y + 140)
      else await page.mouse.click(x, y)
      await expect.poll(() => popupRequests(page)).toHaveLength(1)
      const [clicked] = await popupRequests(page)
      await sendPopupLine(page, popupUpdate(1, false, clicked.lat, clicked.lng, 62.4, building))
      await endPopup(page)
      const popup = page.locator('[data-testid="detail-popup"]:visible')
      const level = popup.getByTestId('noise-badge').getByText('15', { exact: true })
      await expect(level).toBeVisible()
      return { popup, level }
    }

    async function openDetail(level: Locator) {
      if (device === 'phone') await level.tap()
      else await level.hover()
    }

    test('the level opens to the most and least exposed façades, never shown in the first view', async ({ page }, info) => {
      const { popup, level } = await answerBuilding(page, {
        id: '00fd00b300053ace', height_m: 17, facade_receivers: 25, outline: [],
        most_exposed: exposedFacade(68.7, 39, 14), least_exposed: exposedFacade(47.5, 238, 22),
      })
      await expect(popup).not.toContainText('exposed')
      await expect(page.getByRole('tooltip')).toHaveCount(0)
      await page.screenshot({ path: info.outputPath(`facades-first-view-${device}.png`) })

      await openDetail(level)
      const tooltip = page.getByRole('tooltip')
      // First: under the level's explanation a visitor sent here for the façades missed the line.
      await expect(tooltip).toHaveText(/^Most exposed façade 68\.7 dB · least 47\.5 dB Lden/)
      const bounds = await tooltip.boundingBox()
      const viewport = page.viewportSize()!
      expect(bounds!.x).toBeGreaterThanOrEqual(0)
      expect(bounds!.x + bounds!.width).toBeLessThanOrEqual(viewport.width)
      await page.screenshot({ path: info.outputPath(`facades-detail-${device}.png`) })
    })

    test('an answer without the façade extremes opens to no façade line', async ({ page }) => {
      const { level } = await answerBuilding(page, { id: '00fd00b300053ace', height_m: 17, facade_receivers: 25, outline: [] })
      await openDetail(level)
      const tooltip = page.getByRole('tooltip')
      await expect(tooltip).toContainText('How loud the place sounds')
      await expect(tooltip).not.toContainText('exposed')
    })
  })
}
