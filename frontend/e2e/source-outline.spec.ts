// Opening a site's row draws its boundary; late responses cannot draw a site after it is closed.
import { expect, test } from '@playwright/test'
import { MAP_YEAR } from '../src/lib/map-year'
import { popupUpdate, roadContributor } from './answers'
import { canvasCenter, endPopup, installHermeticMap, mapUrl, pngCenterPixel, PHONE, POINT, sendPopupLine, SOURCE_DB } from './support'

for (const display of [
  { name: 'desktop', options: { viewport: { width: 1280, height: 720 } } },
  { name: 'phone', options: PHONE },
]) {
  test.describe(display.name, () => {
    test.use(display.options)
    test('a mapped site loads on opening, paints its area and drops a late response after closing', async ({ page }) => {
      await installHermeticMap(page, POINT)
      const id = 'fedcba9876543210'
      const { lat, lng } = POINT
      const outline = {
        type: 'FeatureCollection',
        features: [{ type: 'Feature', properties: {}, geometry: {
          type: 'Polygon', coordinates: [[[lng - 0.05, lat - 0.05], [lng + 0.05, lat - 0.05],
            [lng + 0.05, lat + 0.05], [lng - 0.05, lat + 0.05], [lng - 0.05, lat - 0.05]]],
        } }],
      }
      let requests = 0
      let release!: () => void
      let held = Promise.resolve()
      await page.route('**/api/source-outline/**', async route => {
        expect(new URL(route.request().url()).searchParams.get('year')).toBe(MAP_YEAR)
        requests++
        await held
        await route.fulfill({ json: outline }).catch(() => {})
      })
      await page.goto(mapUrl(POINT))
      const { x, y } = await canvasCenter(page)
      await page.mouse.click(x, y)
      const data = popupUpdate(1, true, lat, lng, SOURCE_DB)
      data.top_contributors = [{
        ...roadContributor(SOURCE_DB), id, name: 'Fixture works', source_type: 'industrial',
        metadata: { source_type: 'factory', area_m2: 10_000 }, geometry: [[[lat, lng]]],
      }]
      await sendPopupLine(page, data)
      const row = page.getByRole('button', { name: /^Fixture works/ }).filter({ visible: true })
      await expect(row).toBeVisible()
      expect(requests).toBe(0)
      const shade = async () => (await pngCenterPixel(page,
        await page.screenshot({ clip: { x: x + 60, y: y - 60, width: 1, height: 1 } })))[0]
      await expect.poll(shade).toBeLessThan(10)
      await row.click()
      await expect.poll(() => requests).toBe(1)
      await expect.poll(shade).toBeGreaterThan(50)
      await row.click()
      await expect.poll(shade).toBeLessThan(10)

      // A new site has no previous outline to reuse while its request is outstanding.
      const final = popupUpdate(2, false, lat, lng, SOURCE_DB)
      final.top_contributors = [{ ...data.top_contributors[0], id: 'fedcba9876543211' }]
      await sendPopupLine(page, final)
      await endPopup(page)
      held = new Promise<void>(resolve => { release = resolve })
      await row.click()
      await expect.poll(() => requests).toBe(2)
      await expect.poll(shade).toBeLessThan(10)
      await row.click()
      release()
      await expect.poll(shade).toBeLessThan(10)
      await expect(page.getByTestId('noise-badge').filter({ visible: true })).toHaveText('15 sone Nden')
    })

    test('a military range is a row of the list: its count or "typical range", then its shots and one shot here', async ({ page }) => {
      await installHermeticMap(page, POINT)
      await page.route('**/api/source-outline/**', route => route.fulfill({ json: { type: 'FeatureCollection', features: [] } }))
      await page.goto(mapUrl(POINT))
      const { x, y } = await canvasCenter(page)
      await page.mouse.click(x, y)
      const { lat, lng } = POINT
      const range = (id: string, name: string, shots: number, more: object, bands?: (number | null)[]) => ({
        ...roadContributor(SOURCE_DB), id, name, source_type: 'industrial', distance_m: 99, geometry: [[[lat, lng] as [number, number]]],
        ...(bands ? { shot_bands_db: bands } : {}),
        metadata: {
          name, source_type: 'military_range', area_m2: null, sound_power_dba: 125.0, field_km2: 0.71,
          events_per_day: [shots / 365, 0, 0], duty: [0.04, 0, 0], weapons: 'rifle', firing_days: null,
          typical_shots: false, record: null, record_url: null, shots_from: null, ...more,
        },
      })
      const data = popupUpdate(1, false, lat, lng, SOURCE_DB)
      data.top_contributors = [
        range('00000000000000b1', 'Counted range', 650_000, {
          record: 'Fixture publisher', record_url: 'https://example.org/range', shots_from: 'its permit application',
        }, [36, 42, 46, 44, 42, 34, 29, 15]),
        range('00000000000000b2', 'Field with notices', 1_330_000, {
          source_type: 'military_training_area', field_km2: 36.4, weapons: 'rifle;howitzer', firing_days: 166,
          typical_shots: true, record: 'Fixture regiment', record_url: 'https://example.org/notices',
        }, [36, 42, 46, 44, 42, 34, 29, 15]),
        // A building's answer may hear a range in no band: its row has no shot to tell.
        range('00000000000000b3', 'Unheard range', 27_000, { typical_shots: true, field_km2: 0.01 },
          [null, null, null, null, null, null, null, null]),
      ]
      await sendPopupLine(page, data)
      await endPopup(page)
      const row = (name: string) => page.getByRole('button', { name: new RegExp(`^${name}`) }).filter({ visible: true })
      const detailOf = async (name: string) => {
        await row(name).click()
        return row(name).locator('xpath=following-sibling::div[1]')
      }
      await expect(row('Counted range')).toContainText('650k shots/yr')
      await expect(row('Field with notices')).toContainText('typical range')
      await expect(row('Unheard range')).toContainText('typical range')

      const counted = await detailOf('Counted range')
      await expect(counted).toContainText('Area0.71 km²')
      await expect(counted).toContainText('In the level650k rifle shots a year')
      await expect(counted).toContainText('Count fromits permit application')
      await expect(counted).toContainText('One rifle shot hereabout 46 dB(A), 50 dB(C)')
      await expect(counted.getByRole('link', { name: 'Fixture publisher' })).toHaveAttribute('href', 'https://example.org/range')

      const notices = await detailOf('Field with notices')
      await expect(notices).toContainText('Military training area')
      await expect(notices).toContainText('Area36 km²')
      await expect(notices).toContainText('In the level1.3M rifle shots a year')
      await expect(notices).toContainText('Count froma typical range')
      await expect(notices).toContainText('Firing days a year166')
      await expect(notices).toContainText(/One howitzer round here, an estimateabout \d+ dB\(A\), \d+ dB\(C\)/)

      const unheard = await detailOf('Unheard range')
      await expect(unheard).toContainText('In the level27k rifle shots a year')
      await expect(unheard).not.toContainText('shot here')
      await expect(page.getByText('Infinity')).toHaveCount(0)
      await expect(page.getByText('Not in the level')).toHaveCount(0)
    })
  })
}
