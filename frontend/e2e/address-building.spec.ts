// A house-number result opens the building whose outline passes by it: the map flies close to the house,
// asks the popup as an address, outlines the building answered, and the link and an opened row keep the
// mark; a free click beside the building stays an outdoor point, and its answer outlines nothing.
import { expect, test, type Page } from '@playwright/test'
import { ADDRESS_FLIGHT_ZOOM, SEARCH_FLIGHT_ZOOM } from '../src/lib/search-flight'
import { popupUpdate } from './answers'
import { PHONE, POINT, endPopup, installHermeticMap, mapUrl, popupRequests, sendPopupLine } from './support'

/** The number's point on a corner of its building, where a vertex-mapped address lies: 200 m from the
 *  hermetic world's point, on the black base map. */
const AT = { lat: POINT.lat + 0.0018, lng: POINT.lng + 0.0028 }
const LAT_PER_M = 1 / 111_320
const LNG_PER_M = LAT_PER_M / Math.cos((POINT.lat * Math.PI) / 180)
/** A 20 x 12 m building west and south of the address, its north-east corner on it. */
const BUILDING = {
  id: '013100cf00018800', height_m: 8, facade_receivers: 14,
  outline: [[[AT.lat, AT.lng], [AT.lat, AT.lng - 20 * LNG_PER_M], [AT.lat - 12 * LAT_PER_M, AT.lng - 20 * LNG_PER_M],
    [AT.lat - 12 * LAT_PER_M, AT.lng], [AT.lat, AT.lng]]] as [number, number][][],
}

const camera = (page: Page) => new URLSearchParams(new URL(page.url()).hash.slice(1))

/** Where `at` is on the screen: the camera of the link, its centre in the middle of the padded view. */
async function screenOf(page: Page, at: { lat: number; lng: number }): Promise<{ x: number; y: number }> {
  const view = camera(page)
  const [top, right, bottom, left] = (view.get('pad') ?? '0,0,0,0').split(',').map(Number)
  const box = (await page.locator('canvas.maplibregl-canvas').boundingBox())!
  const worldPixels = 512 * 2 ** Number(view.get('z'))
  const mercatorY = (lat: number) => (1 - Math.asinh(Math.tan((lat * Math.PI) / 180)) / Math.PI) / 2
  return {
    x: box.x + box.width * (left + (1 - left - right) / 2) + ((at.lng - Number(view.get('lng'))) / 360) * worldPixels,
    y: box.y + box.height * (top + (1 - top - bottom) / 2) + (mercatorY(at.lat) - mercatorY(Number(view.get('lat')))) * worldPixels,
  }
}

/** The bright pixels within 60 px of the address on the black base map: the marker's, and the outline's
 *  blue line on its white casing. */
async function markedPixels(page: Page): Promise<number> {
  const { x, y } = await screenOf(page, AT)
  const png = await page.screenshot({ clip: { x: x - 60, y: y - 60, width: 120, height: 120 } })
  return page.evaluate(async source => {
    const image = new Image()
    image.src = source
    await image.decode()
    const canvas = document.createElement('canvas')
    canvas.width = image.width
    canvas.height = image.height
    const context = canvas.getContext('2d')!
    context.drawImage(image, 0, 0)
    const { data } = context.getImageData(0, 0, image.width, image.height)
    let bright = 0
    for (let k = 0; k < data.length; k += 4) {
      if (Math.max(data[k], data[k + 1], data[k + 2]) > 100) bright++
    }
    return bright
  }, `data:image/png;base64,${png.toString('base64')}`)
}

for (const phone of [false, true]) test.describe(phone ? 'phone' : 'desktop', () => {
  if (phone) test.use(PHONE)
  test('an address on its building\'s outline opens the building, outlined and close; a click beside it stays outdoors', async ({ page }) => {
    await installHermeticMap(page, POINT)
    await page.route('**/api/search?**', route => route.fulfill({ json: [
      { display_name: 'Fixture Street 230', secondary: 'Fixture City', lat: AT.lat, lon: AT.lng, address: true },
    ] }))
    await page.goto(mapUrl(POINT))
    await page.getByRole('combobox').fill('Fixture Street 230')
    await page.getByRole('option').click()
    await expect.poll(() => popupRequests(page)).toEqual([{ ...AT, address: true }])
    // At the house, closer than any other result: 17, or the map's own limit when that is lower.
    await expect.poll(() => Number(camera(page).get('z'))).toBeGreaterThan(SEARCH_FLIGHT_ZOOM)
    const zoom = Number(camera(page).get('z'))
    expect(zoom === ADDRESS_FLIGHT_ZOOM || await page.locator('.maplibregl-ctrl-zoom-in').isDisabled()).toBe(true)
    expect([Number(camera(page).get('lat')), Number(camera(page).get('lng'))].map((value, axis) =>
      Math.abs(value - [AT.lat, AT.lng][axis]) < 1e-6)).toEqual([true, true])
    expect(camera(page).get('d')).toBe(`${AT.lat},${AT.lng},address`)

    const markerOnly = await markedPixels(page)
    await sendPopupLine(page, popupUpdate(1, false, AT.lat, AT.lng, 66.1, BUILDING))
    await endPopup(page)
    const popup = page.getByTestId('detail-popup').filter({ visible: true })
    await expect(popup.getByTestId('noise-badge')).toBeVisible()
    await expect.poll(() => markedPixels(page)).toBeGreaterThan(markerOnly + 100)
    await page.screenshot({ path: test.info().outputPath('address-building.png') })

    // An opened row's segments are the same place computed again: as the address.
    await popup.getByRole('button', { name: /Fixture street/ }).click()
    await popup.getByRole('button', { name: /^Segments/ }).click()
    await expect.poll(async () => (await popupRequests(page)).at(-1)).toEqual({ ...AT, address: true, source: '00000000000000aa' })

    // The link opens the same place, its opened row too: the address again.
    await page.reload()
    await expect.poll(() => popupRequests(page)).toEqual([{ ...AT, address: true }])
    await sendPopupLine(page, popupUpdate(1, false, AT.lat, AT.lng, 66.1, BUILDING))
    await endPopup(page, 0)
    await expect.poll(() => popupRequests(page)).toEqual([{ ...AT, address: true }, { ...AT, address: true, source: '00000000000000aa' }])
    await expect.poll(() => markedPixels(page)).toBeGreaterThan(markerOnly + 100)

    // A free click 30 px east of the address, beside the building, is a point outdoors.
    const { x, y } = await screenOf(page, AT)
    if (phone) await page.touchscreen.tap(x + 30, y)
    else await page.mouse.click(x + 30, y)
    await expect.poll(() => popupRequests(page)).toHaveLength(3)
    const beside = (await popupRequests(page))[2]
    expect(beside.address).toBeUndefined()
    expect(beside.lng).toBeGreaterThan(AT.lng)
    expect(camera(page).get('d')).not.toContain('address')
    await sendPopupLine(page, popupUpdate(1, false, beside.lat, beside.lng, 68.2, null))
    await endPopup(page)
    await expect(popup.getByTestId('noise-badge')).toBeVisible()
    await expect.poll(() => markedPixels(page)).toBeLessThan(markerOnly + 20)
  })
})
