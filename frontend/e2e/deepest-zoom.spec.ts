// A link and the zoom-in button take the map to its deepest zoom, and the raster base maps are asked no
// zoom their services do not have: their last real tiles are enlarged instead.
import { expect, test, type Page } from '@playwright/test'
import { MAP_MAX_ZOOM } from '../src/utils/basemaps'
import { POINT, installHermeticMap, mapUrl } from './support'

/** The zoom of every tile the page asks whose address `pattern` matches, its zoom the first group. */
function askedZooms(page: Page, pattern: RegExp): number[] {
  const zooms: number[] = []
  page.on('request', request => {
    const match = request.url().match(pattern)
    if (match) zooms.push(Number(match[1]))
  })
  return zooms
}

const linkZoom = (page: Page) => Number(new URLSearchParams(new URL(page.url()).hash.slice(1)).get('z'))

test('a link and the zoom-in button reach the deepest zoom, where the base maps enlarge their last real tiles', async ({ page }) => {
  await installHermeticMap(page, POINT)
  await page.route('**/World_Imagery/MapServer/tile/**', route => route.fulfill({ status: 204 }))
  const terrain = askedZooms(page, /\.tile\.opentopomap\.org\/(\d+)\//)
  const imagery = askedZooms(page, /\/World_Imagery\/MapServer\/tile\/(\d+)\//)

  // A link one level short of the deepest opens there, and the zoom-in button takes the map down to it.
  await page.goto(mapUrl(POINT, 'road', MAP_MAX_ZOOM - 1))
  await expect.poll(() => linkZoom(page)).toBe(MAP_MAX_ZOOM - 1)
  await expect.poll(() => terrain.length).toBeGreaterThan(0)
  const zoomIn = page.getByRole('button', { name: 'Zoom in', exact: true })
  await zoomIn.click()
  await expect.poll(() => linkZoom(page)).toBe(MAP_MAX_ZOOM)
  await expect(zoomIn).toBeDisabled()
  // OpenTopoMap's zoom 18 is an image reading "max zoom layer = 17".
  await expect.poll(() => Math.max(...terrain)).toBe(17)

  // A link past the deepest zoom opens at it, in a new document; the satellite map shows Esri's last
  // real imagery, 19, and never its grey 20.
  await page.goto(`/?e2e=past${mapUrl(POINT, 'road', MAP_MAX_ZOOM + 1).slice(1).replace('bm=terrain', 'bm=satellite')}`)
  await expect.poll(() => linkZoom(page)).toBe(MAP_MAX_ZOOM)
  await expect.poll(() => Math.max(...imagery)).toBe(19)
})
