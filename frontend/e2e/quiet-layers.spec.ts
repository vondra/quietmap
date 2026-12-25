// Quiet areas preserve data colours and map labels across map styles and tilted views.
import { expect, test, type Page } from '@playwright/test'
import { PHONE, POINT, TILE_Z, afterPaint, canvasCenter, hm3Encoded, installHermeticMap, mapPixels, mapUrl, pngCenterPixel } from './support'

const TRAFFIC = [40, 80, 200, 255]
/** The colours of the base map's labels (utils/basemaps.ts): dark on the standard map, white over the imagery. */
const LABEL: Record<string, number[]> = { Standard: [26, 26, 26, 255], Satellite: [255, 255, 255, 255] }

const uniformTile = (lden: boolean, byte: number) => hm3Encoded(lden, 0, undefined, byte)

const varint = (value: number): number[] => (value < 128 ? [value] : [value % 128 + 128, ...varint(Math.floor(value / 128))])
const bytesField = (field: number, bytes: number[]) => [field << 3 | 2, ...varint(bytes.length), ...bytes]
const textField = (field: number, text: string) => bytesField(field, [...Buffer.from(text)])
const numberField = (field: number, value: number) => [field << 3, ...varint(value)]

/** The base map's vector tile z/x/y holding POINT (none elsewhere): one town there, named "A". */
function townTile(z: number, x: number, y: number): Buffer | null {
  const EXTENT = 4096
  const worldX = (POINT.lng + 180) / 360 * 2 ** z
  const worldY = (1 - Math.asinh(Math.tan(POINT.lat * Math.PI / 180)) / Math.PI) / 2 * 2 ** z
  if (Math.floor(worldX) !== x || Math.floor(worldY) !== y) return null
  // A town of the largest size class, for the largest letter.
  const properties = { kind: textField(1, 'locality'), name: textField(1, 'A'), min_zoom: numberField(5, 9), population_rank: numberField(5, 12) }
  const town = [
    ...bytesField(2, Object.keys(properties).flatMap((_, index) => [index, index])),
    ...numberField(3, 1), // a point
    // MoveTo the town: zigzag deltas from the tile's corner, positive.
    ...bytesField(4, [9, ...[worldX, worldY].flatMap(world => varint(2 * Math.round(world % 1 * EXTENT)))]),
  ]
  return Buffer.from(bytesField(3, [
    ...textField(1, 'places'),
    ...bytesField(2, town),
    ...Object.keys(properties).flatMap(key => textField(3, key)),
    ...Object.values(properties).flatMap(value => bytesField(4, value)),
    ...numberField(5, EXTENT),
    ...numberField(15, 2), // the vector tile specification's version
  ]))
}

/** The font's glyphs: an "A" that is a solid block (a signed distance field inside everywhere), so
 *  the town's label covers POINT in the label's own colour. */
function blockGlyphs(fontstack: string): Buffer {
  const SIZE = 24, BORDER = 3
  const letter = [
    ...numberField(1, 'A'.charCodeAt(0)),
    ...bytesField(2, Array<number>((SIZE + 2 * BORDER) ** 2).fill(255)),
    ...numberField(3, SIZE), ...numberField(4, SIZE),
    ...numberField(5, 0), ...numberField(6, 0), // its left and top bearings
    ...numberField(7, SIZE),
  ]
  return Buffer.from(bytesField(1, [...textField(1, fontstack), ...textField(2, '0-255'), ...bytesField(3, letter)]))
}

async function colourPng(page: Page, rgba: number[]): Promise<Buffer> {
  const base64 = await page.evaluate(rgba => {
    const canvas = document.createElement('canvas')
    canvas.width = canvas.height = 32
    const ctx = canvas.getContext('2d')!
    ctx.fillStyle = `rgba(${rgba.slice(0, 3).join(',')},${rgba[3] / 255})`
    ctx.fillRect(0, 0, 32, 32)
    return canvas.toDataURL().split(',')[1]
  }, rgba)
  return Buffer.from(base64, 'base64')
}

async function fixtures(page: Page) {
  await installHermeticMap(page, POINT)
  const [traffic, black] = await Promise.all([TRAFFIC, [0, 0, 0, 255]].map(rgba => colourPng(page, rgba)))
  await page.route('**/api/me', route => route.fulfill({ status: 401, body: '{}' }))
  await page.route('**/api/raster/traffic/**', route => route.fulfill({ contentType: 'image/png', body: traffic }))
  await page.route('**/api/tiles/b1/**/*.bin', route => {
    const source = new URL(route.request().url()).pathname.split('/')[4]
    const lden = source.startsWith('lden-')
    // Quiet total: 0.5 sone / 30 dB; the selected road layer has a visible colour.
    return route.fulfill({ contentType: 'application/octet-stream', body: uniformTile(lden, source.endsWith('total') ? 60 : 100) })
  })
  // The base map's one label in this world: a town at the point, its letter a block.
  await page.route('**/api/basemap/*/*/*.mvt', route => {
    const [z, x, y] = new URL(route.request().url()).pathname.match(/\d+/g)!.map(Number)
    const tile = townTile(z, x, y)
    return tile ? route.fulfill({ contentType: 'application/x-protobuf', body: tile }) : route.fulfill({ status: 204 })
  })
  await page.route('**/api/basemap/fonts/*/0-255.pbf', route => route.fulfill({
    contentType: 'application/x-protobuf',
    body: blockGlyphs(decodeURIComponent(new URL(route.request().url()).pathname.split('/')[4])),
  }))
  await page.route('**/World_Imagery/MapServer/tile/**', route => route.fulfill({ contentType: 'image/png', body: black }))
}

async function centrePixel(page: Page) {
  await afterPaint(page)
  return pngCenterPixel(page, await page.locator('canvas.maplibregl-canvas').screenshot())
}

async function controls(page: Page, phone: boolean, action: () => Promise<unknown>) {
  if (phone) await page.getByRole('button', { name: 'Toggle layers panel', exact: true }).click()
  else await page.getByRole('tab', { name: 'Layers', exact: true }).click()
  const advanced = page.getByRole('button', { name: 'Advanced', exact: true }).filter({ visible: true })
  if (await advanced.getAttribute('aria-expanded') === 'false') await advanced.click()
  await action()
  const close = page.getByRole('button', { name: phone ? 'Drag to close' : 'Fold', exact: true })
  await close.click()
  await expect(close).toBeHidden()
}

async function touchGesture(page: Page, start: { x: number; y: number }[], end: { x: number; y: number }[]) {
  const touch = await page.context().newCDPSession(page)
  for (let step = 0; step <= 12; step++) {
    await touch.send('Input.dispatchTouchEvent', {
      type: step ? 'touchMove' : 'touchStart',
      touchPoints: start.map((point, id) => ({ id,
        x: point.x + (end[id].x - point.x) * step / 12,
        y: point.y + (end[id].y - point.y) * step / 12,
      })),
    })
    await afterPaint(page)
  }
  await touch.send('Input.dispatchTouchEvent', { type: 'touchEnd', touchPoints: [] })
  await touch.detach()
}

const isGreen = ([r, g, b]: number[]) => g > r + 40 && g > b + 30

async function expectGreen(page: Page) {
  await expect.poll(async () => isGreen(await centrePixel(page))).toBe(true)
}

for (const phone of [false, true]) test.describe(phone ? 'phone' : 'desktop', () => {
  if (phone) test.use({ ...PHONE, deviceScaleFactor: 2 })
  test('a shared quiet zone uses the finer total on both screens and starts at zoom five', async ({ page }) => {
    await installHermeticMap(page, POINT)
    const quiet = uniformTile(false, 60), loud = uniformTile(false, 100)
    await page.route('**/api/tiles/b1/total/**/*.bin', route => {
      const zoom = Number(new URL(route.request().url()).pathname.split('/')[5])
      return route.fulfill({ contentType: 'application/octet-stream', body: [5, 6, 11].includes(zoom) ? quiet : loud })
    })
    for (const zoom of [10, 5]) {
      const total = page.waitForResponse(`**/api/tiles/b1/total/${zoom + 1}/**/*.bin`)
      await page.goto(mapUrl(POINT, '', zoom) + '&qc=1&panel=none')
      await Promise.all([expectGreen(page), total])
    }
    await page.goto(mapUrl(POINT, '', 4) + '&qc=1&panel=none')
    await afterPaint(page)
    await expect.poll(() => centrePixel(page)).toEqual([0, 0, 0, 255])
    if (!phone) {
      const all = mapUrl(POINT, 'road,railway,industrial,building,ship,aircraft', 10) + '&panel=none'
      await page.goto(all + '&qc=1')
      const { x, y } = await canvasCenter(page)
      await page.mouse.move(x, y)
      await expect(page.getByTestId('heatmap-hover')).toHaveText('0.50 sone')
      await page.goto(all)
      await page.mouse.move(x + 1, y)
      await expect(page.getByTestId('heatmap-hover')).toHaveText('2.0 sone')
    }
  })
  test('a square the painter left out is quiet, a building without an outdoor wall is not', async ({ page }) => {
    // At zoom 10 the map shows the tiles of zoom 11, four of the painter's squares in each.
    await installHermeticMap(page, POINT)
    const TILE = 512, SQUARE = TILE / 2
    const left = POINT.tx % 2 * SQUARE, top = POINT.ty % 2 * SQUARE
    // The squares around the point's hold a level, the point's own none, or one in its first cell.
    const tile = (around: number, first = 255) => hm3Encoded(false, 0, grid => {
      for (let at = 0; at < grid.length; at++) {
        const x = at % TILE - left, y = Math.floor(at / TILE) - top
        if (x < 0 || x >= SQUARE || y < 0 || y >= SQUARE) grid[at] = around
      }
      grid[top * TILE + left] = first
    })
    let total: Buffer
    await page.route('**/api/tiles/b1/total/**/*.bin', route => route.fulfill({ contentType: 'application/octet-stream', body: total }))
    await page.goto(mapUrl(POINT, '', 10) + '&qc=1&panel=none')
    for (const nothingNear of [tile(100), Buffer.alloc(0)]) {
      total = nothingNear
      await page.reload()
      await expectGreen(page)
    }
    total = tile(60, 100)
    await page.reload()
    const places = [[POINT.lat, POINT.lng], [POINT.lat, POINT.lng + 360 / 2 ** TILE_Z]]
    await expect.poll(async () => (await mapPixels(page, POINT, places, 10)).map(isGreen)).toEqual([false, true])
  })
  test('the panel lists the noise layers in the owner\'s order and the surroundings under Advanced, after the quantity', async ({ page }) => {
    await installHermeticMap(page, POINT)
    await page.goto(mapUrl(POINT, '') + '&panel=none')
    await controls(page, phone, async () => {
      const rows = page.locator('[data-testid^="layer-"]').filter({ visible: true })
      expect(await rows.evaluateAll(each => each.map(row => row.getAttribute('data-testid'))))
        .toEqual(['layer-road', 'layer-railway', 'layer-aircraft', 'layer-industrial', 'layer-building', 'layer-ship'])
      const top = async (locator: ReturnType<Page['getByTestId']>) => (await locator.filter({ visible: true }).boundingBox())!.y
      const quantity = await top(page.getByTestId('metric-lden'))
      const surroundings = await top(page.getByTestId('surroundings-switch'))
      const firstDataLayer = await top(page.getByTestId('data-layer-elevation'))
      expect(quantity).toBeLessThan(surroundings)
      expect(surroundings).toBeLessThan(firstDataLayer)
      await expect(page.getByRole('radio', { name: 'Nden sone', exact: true }).filter({ visible: true })).toBeVisible()
      await expect(page.getByRole('radio', { name: 'Lden dB', exact: true }).filter({ visible: true })).toBeVisible()
    })
  })
  test('the surroundings take the painted map\'s place from the layers, in either quantity, and stay in the address', async ({ page }) => {
    // The total is 0.5 sone everywhere; every other source, the surroundings among them, 2 sone.
    // Two sources are on: the layer rests them and gives them back.
    await fixtures(page)
    await page.goto(mapUrl(POINT, 'road,railway') + '&panel=none')
    const surroundings = page.getByRole('button', { name: 'Surroundings (200 m)', exact: true }).filter({ visible: true })
    const road = page.getByTestId('layer-road').filter({ visible: true })
    const ship = page.getByTestId('layer-ship').filter({ visible: true })
    const drawn = page.waitForResponse('**/api/tiles/b1/surroundings/**/*.bin')
    await controls(page, phone, async () => {
      await surroundings.click()
      // The surroundings are of every layer together: the source switches rest.
      await expect(road).toBeDisabled()
    })
    await drawn
    expect(new URL(page.url()).hash).toContain('sur=1')
    expect(new URL(page.url()).hash).toContain('ro=road,railway')
    if (!phone) {
      const { x, y } = await canvasCenter(page)
      await page.mouse.move(x, y)
      await expect(page.getByTestId('heatmap-hover')).toHaveText('2.0 sone')
    }
    const decibels = page.waitForResponse('**/api/tiles/b1/lden-surroundings/**/*.bin')
    await controls(page, phone, () => page.getByTestId('metric-lden').filter({ visible: true }).click())
    await decibels
    // The address reopens the layer; switched off, the painted map and its switches are back.
    await page.reload()
    const paintedAgain = page.waitForResponse('**/api/tiles/b1/lden-road/**/*.bin')
    await controls(page, phone, async () => {
      await expect(surroundings).toHaveAttribute('aria-pressed', 'true')
      await surroundings.click()
      await expect(road).toBeEnabled()
      await expect(road).toHaveAttribute('aria-pressed', 'true')
      await expect(ship).toHaveAttribute('aria-pressed', 'false')
    })
    await paintedAgain
    expect(new URL(page.url()).hash).not.toContain('sur=1')
  })
  test('a reachable area keeps stay pins clear whether drawn late or opened from its address', async ({ page }) => {
    await fixtures(page)
    const stayPoint = [POINT.lat, POINT.lng + 0.002] as const
    await page.route('**/api/stay?**', route => route.fulfill({ json: { listings: [{
      id: 'area-stay', name: 'Area stay', lat: stayPoint[0], lng: stayPoint[1], total: 200,
      stars: 4, score: 8, reviews: 100, guests: 2, bedrooms: 1, freeCancellation: false,
      thumbnail: null, url: 'https://www.stay22.com/allez/roam/area-stay',
    }], nights: 2, currency: 'EUR', expiresIn: 3600 } }))
    let draw!: () => void
    const ready = new Promise<void>(resolve => { draw = resolve })
    await page.route('**/api/isochron?**', async route => {
      await ready
      const x = POINT.lng, y = POINT.lat
      await route.fulfill({ json: { type: 'FeatureCollection', features: [{ type: 'Feature', properties: { mode: 'walk' },
        geometry: { type: 'Polygon', coordinates: [[[x - 0.004, y - 0.004], [x + 0.004, y - 0.004], [x + 0.004, y + 0.004], [x - 0.004, y + 0.004], [x - 0.004, y - 0.004]]] } }] } })
    })
    await page.goto(`${mapUrl(POINT, 'road', 14)}&stay=1&reach=${POINT.lat},${POINT.lng},12,walk&panel=none`)
    // Opening the point may move it clear of the phone's sheet. Sample each geographic place
    // against the settled camera, not the screen pixel it occupied before the selection.
    const camera = () => {
      const state = new URLSearchParams(new URL(page.url()).hash.slice(1))
      return { ...POINT, lat: Number(state.get('lat')), lng: Number(state.get('lng')) }
    }
    const pin = async () => (await mapPixels(page, camera(), [stayPoint], 14))[0]
    // How much bluer than the ground beside it the area is, blue against red: the standard map's
    // light ground has no blue to gain.
    const areaBlue = async () => {
      const [inside, outside] = await mapPixels(page, camera(), [[POINT.lat, POINT.lng - 0.002], [POINT.lat, POINT.lng - 0.006]], 14)
      return (inside[2] - inside[0]) - (outside[2] - outside[0])
    }
    await expect.poll(pin).toEqual([51, 65, 85, 255])
    const received = page.waitForResponse(response => response.url().includes('/api/isochron?'))
    draw(); await received
    await expect.poll(areaBlue).toBeGreaterThan(20)
    await expect.poll(pin).toEqual([51, 65, 85, 255])
    for (const name of ['Standard', 'Terrain']) {
      await page.getByRole('button', { name, exact: true }).filter({ visible: true }).click()
      const centre = expect.poll(() => centrePixel(page))
      await (name === 'Standard' ? centre.toEqual(LABEL.Standard) : centre.not.toEqual(LABEL.Standard))
      await expect.poll(areaBlue).toBeGreaterThan(20)
      await expect.poll(pin).toEqual([51, 65, 85, 255])
    }
    const selectionPixels = () => mapPixels(page, camera(),
      [[stayPoint[0], stayPoint[1] - 0.0001], [stayPoint[0], stayPoint[1] + 0.00015]], 14)
    await page.evaluate(point => { location.hash += `&d=${point.join(',')}` }, [stayPoint[0], stayPoint[1] + 0.0003])
    await expect.poll(selectionPixels).toEqual([[51, 65, 85, 255], [59, 130, 246, 255]])
    await page.reload()
    await expect.poll(areaBlue).toBeGreaterThan(20)
    await expect.poll(selectionPixels).toEqual([[51, 65, 85, 255], [59, 130, 246, 255]])
  })

  test('quiet zones preserve data colours and labels through toggles and basemap changes', async ({ page }) => {
    test.setTimeout(60_000)
    const errors: string[] = []
    page.on('pageerror', error => errors.push(error.message))
    await fixtures(page)
    await page.goto(mapUrl(POINT, 'road', 14))
    await canvasCenter(page)
    if (phone) await page.getByRole('button', { name: 'Toggle layers panel', exact: true }).click()
    await page.getByRole('button', { name: 'Quiet zones', exact: true }).filter({ visible: true }).click()
    await page.getByRole('button', { name: phone ? 'Drag to close' : 'Fold', exact: true }).click()
    await expectGreen(page)

    await controls(page, phone, async () => {
      await page.getByTestId('data-layer-traffic').filter({ visible: true }).click()
    })
    await expect.poll(() => centrePixel(page)).toEqual(TRAFFIC)

    // Removing and adding the data again must restore the same order.
    await controls(page, phone, () => page.getByTestId('data-layer-traffic').filter({ visible: true }).click())
    await expectGreen(page)
    await controls(page, phone, () => page.getByTestId('data-layer-traffic').filter({ visible: true }).click())
    await expect.poll(() => centrePixel(page)).toEqual(TRAFFIC)
    // A shared link starts with both layers enabled, before the map has chosen its anchor.
    await expect(page).toHaveURL(/data=traffic/)
    await page.reload()
    await expect.poll(() => centrePixel(page)).toEqual(TRAFFIC)

    for (const name of ['Standard', 'Satellite', 'Terrain']) {
      await page.getByRole('button', { name, exact: true }).filter({ visible: true }).click()
      await expect.poll(() => centrePixel(page)).toEqual(LABEL[name] ?? TRAFFIC)
    }

    // Quiet zones also work with every noise layer off, in both quantities.
    await controls(page, phone, async () => {
      await page.getByTestId('data-layer-traffic').filter({ visible: true }).click()
      await page.getByTestId('layer-road').filter({ visible: true }).click()
    })
    await expectGreen(page)
    for (const metric of ['Nden sone', 'Lden dB']) {
      await controls(page, phone, async () => {
        await page.getByRole('radio', { name: metric, exact: true }).filter({ visible: true }).click()
        await page.getByTestId('quiet-threshold').filter({ visible: true }).fill('0')
        await expect(page).toHaveURL(new RegExp(`qt=${metric === 'Nden sone' ? '0.25' : '20'}(?:&|$)`))
      })
      await expect.poll(() => centrePixel(page)).toEqual([0, 0, 0, 255])
      await controls(page, phone, async () => {
        const slider = page.getByTestId('quiet-threshold').filter({ visible: true })
        await slider.fill((await slider.getAttribute('max'))!)
        await expect(page).toHaveURL(new RegExp(`qt=${metric === 'Nden sone' ? '4' : '55'}(?:&|$)`))
      })
      await expectGreen(page)
    }
    await controls(page, phone, async () => {
      await page.getByRole('radio', { name: 'Nden sone', exact: true }).filter({ visible: true }).click()
      await page.getByTestId('layer-road').filter({ visible: true }).click()
    })
    await expectGreen(page)
    // Tilt with two fingers or a right drag, then cover both composite and tile rasters.
    const centre = await canvasCenter(page)
    if (phone) await touchGesture(page,
      [-60, 60].map(dx => ({ x: centre.x + dx, y: centre.y })),
      [-60, 60].map(dx => ({ x: centre.x + dx, y: centre.y - 120 })))
    else {
      await page.mouse.move(centre.x, centre.y)
      await page.mouse.down({ button: 'right' })
      await page.mouse.move(centre.x, centre.y - 120, { steps: 12 })
      await page.mouse.up({ button: 'right' })
    }
    await page.mouse.move(0, 0) // Keep the hover tooltip outside the sampled map area.
    for (const zoom of [14, 10]) {
      if (zoom === 10) {
        if (phone) {
          await touchGesture(page,
            [-120, 120].map(dx => ({ x: centre.x + dx, y: centre.y })),
            [-7.5, 7.5].map(dx => ({ x: centre.x + dx, y: centre.y })))
        } else for (let step = 0; step < 4; step++) {
          await page.getByRole('button', { name: 'Zoom out', exact: true }).click()
          await expect(page).toHaveURL(url => Number(new URLSearchParams(url.hash.slice(1)).get('z')) === 13 - step)
        }
        await expect.poll(() => Number(new URLSearchParams(new URL(page.url()).hash.slice(1)).get('z'))).toBeLessThan(11)
      }
      await expect.poll(async () => {
        const png = await page.locator('canvas.maplibregl-canvas').screenshot()
        return page.evaluate(async data => {
          const image = new Image(); image.src = data; await image.decode()
          const canvas = document.createElement('canvas'); canvas.width = image.width; canvas.height = image.height
          const ctx = canvas.getContext('2d')!; ctx.drawImage(image, 0, 0)
          const pixels = ctx.getImageData(image.width * 0.3, image.height * 0.3, image.width * 0.4, image.height * 0.4).data
          for (let at = 0; at < pixels.length; at += 4) if (pixels[at + 1] <= pixels[at] + 40 || pixels[at + 1] <= pixels[at + 2] + 30) return false
          return true
        }, `data:image/png;base64,${png.toString('base64')}`)
      }).toBe(true)
    }
    await page.screenshot({ path: test.info().outputPath('quiet-underlays.png') })
    expect(errors).toEqual([])
  })
})
