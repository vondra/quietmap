// A phone opening a close link on a slow line: until its view is in, noise and base map, the map asks for no noise
// tile but the view's own (the over-zoom composite's margin, the ancestor ring and previews would share the line with
// them and were most of a first visit's bytes); they come after, even when the base map's last tile fails.
import { expect, test } from '@playwright/test'
import { PHONE, POINT, TILE_Z, afterPaint, canvasCenter, installHermeticMap, mapUrl, pngCenterPixel } from './support'

test.use(PHONE)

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
  // The base map's first tile asked is held until the noise is painted, then fails: a failed tile ends no frame.
  let failBaseMapTile = () => {}
  const baseMapTileFails = new Promise<void>(resolve => { failBaseMapTile = resolve })
  let held = false
  await page.route(/\.tile\.opentopomap\.org\//, async route => {
    if (held) return route.fallback()
    held = true
    await baseMapTileFails
    await route.fulfill({ status: 500 })
  })
  await page.goto(mapUrl(POINT, 'road', TILE_Z + 2))
  // The phone's view at two zooms over the published one: the point's tile and the one below it.
  const view = [`${TILE_Z}/${POINT.tx}/${POINT.ty}`, `${TILE_Z}/${POINT.tx}/${POINT.ty + 1}`]
  // Past the ring's 600 ms and a few frames: only the view's own tiles, once each.
  await page.waitForTimeout(1500)
  expect([...asked].sort()).toEqual(view)

  answerViewTiles()
  const { canvas } = await canvasCenter(page)
  await expect.poll(async () => {
    await afterPaint(page)
    const [red, green, blue] = await pngCenterPixel(page, await canvas.screenshot())
    return red > green + 35 && red > blue + 35
  }).toBe(true)
  // The noise is in, the base map is not: still nothing around the view.
  await page.waitForTimeout(1500)
  expect([...asked].sort()).toEqual(view)

  failBaseMapTile()
  // Then the composite's margin and the ancestor ring, three zooms up.
  await expect.poll(() => asked.some(tile => tile.startsWith(`${TILE_Z}/`) && !view.includes(tile))).toBe(true)
  await expect.poll(() => asked.some(tile => tile.startsWith(`${TILE_Z - 3}/`))).toBe(true)
})
