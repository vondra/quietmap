// A phone opening a close link on a slow line: until the noise tiles of its view are in, the map asks for no other
// noise tile (the over-zoom composite's margin, the ancestor ring and previews would share the line with them and
// were most of a first visit's bytes); they come after, and the view's noise is painted.
import { expect, test } from '@playwright/test'
import { PHONE, POINT, TILE_Z, afterPaint, canvasCenter, installHermeticMap, mapUrl, pngCenterPixel } from './support'

test.use(PHONE)

const ZOOM = TILE_Z + 2

/** The published zoom's tiles under the phone's view, centred on POINT (a tile is 512 px wide at its own zoom). */
function viewTiles(): Set<string> {
  const scale = 512 * 2 ** (ZOOM - TILE_Z)
  const [cx, cy] = [POINT.tx + (POINT.px + 0.5) / 512, POINT.ty + (POINT.py + 0.5) / 512]
  const [halfWidth, halfHeight] = [PHONE.viewport.width / 2 / scale, PHONE.viewport.height / 2 / scale]
  const tiles = new Set<string>()
  for (let x = Math.floor(cx - halfWidth); x <= Math.floor(cx + halfWidth); x++) {
    for (let y = Math.floor(cy - halfHeight); y <= Math.floor(cy + halfHeight); y++) tiles.add(`${TILE_Z}/${x}/${y}`)
  }
  return tiles
}

test('a close link asks for the noise tiles of its view first and for those around it after', async ({ page }) => {
  await installHermeticMap(page, POINT)
  const asked: string[] = []
  let answerViewTiles = () => {}
  const viewTilesAnswered = new Promise<void>(resolve => { answerViewTiles = resolve })
  await page.route('**/api/tiles/b1/**/*.bin', async route => {
    asked.push(new URL(route.request().url()).pathname.replace(/^\/api\/tiles\/b1\/road\/(.*)\.bin$/, '$1'))
    await viewTilesAnswered
    await route.fallback()
  })
  await page.goto(mapUrl(POINT, 'road', ZOOM))
  const view = viewTiles()
  await expect.poll(() => asked.length).toBeGreaterThan(0)
  // Past the ring's 600 ms and a few frames: still only the view's own tiles.
  await page.waitForTimeout(1500)
  expect(asked.filter(tile => !view.has(tile))).toEqual([])

  answerViewTiles()
  const { canvas } = await canvasCenter(page)
  await expect.poll(async () => {
    await afterPaint(page)
    const [red, green, blue] = await pngCenterPixel(page, await canvas.screenshot())
    return red > green + 35 && red > blue + 35
  }).toBe(true)
  // Then the composite's margin and the ancestor ring, three zooms up.
  await expect.poll(() => asked.some(tile => tile.startsWith(`${TILE_Z}/`) && !view.has(tile))).toBe(true)
  await expect.poll(() => asked.some(tile => tile.startsWith(`${TILE_Z - 3}/`))).toBe(true)
})
