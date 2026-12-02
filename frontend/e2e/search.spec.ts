// A search, its address results and the selected place form one column on desktop and phone.
import { expect, test } from '@playwright/test'
import { popupUpdate } from './answers'
import { PHONE, POINT, canvasCenter, installHermeticMap, mapUrl, popupRequests, sendPopupLine } from './support'

for (const phone of [false, true]) test.describe(phone ? 'phone' : 'desktop', () => {
  if (phone) test.use(PHONE)
  test('two nearby history rows reopen and rename their own receivers after a reload', async ({ page }) => {
    await installHermeticMap(page, POINT)
    const url = mapUrl(POINT) + '&m=lden'
    await page.goto(url)
    const a = { lat: 50.00505, lng: 21.959486 }, b = { lat: 50.0054, lng: 21.959947 }
    const c = { lat: 50.005264, lng: 21.959733 }
    const search = page.getByRole('combobox'), rows = page.getByRole('option')
    const field = page.getByTestId('open-place').getByTestId('place-title')
    async function answer(at: typeof a, db: number) {
      await expect.poll(async () => (await popupRequests(page)).at(-1)).toEqual(at)
      await sendPopupLine(page, popupUpdate(1, false, at.lat, at.lng, db))
      await expect(page.getByTestId('open-place')).toContainText(db.toFixed(1) + ' dB')
    }
    for (const [at, db] of [[a, 68.8], [b, 66], [c, 70.1]] as const) {
      await search.fill(`${at.lat}, ${at.lng}`)
      await rows.click()
      await answer(at, db)
    }
    await field.fill('P25 microphone')
    await field.press('Enter')
    await search.click()
    await expect(rows).toHaveCount(2)
    await expect(rows.filter({ hasText: 'P25 microphone' })).toHaveCount(1)
    await rows.filter({ hasText: '68.8 dB' }).getByRole('button').first().click()
    await answer(a, 68.8)
    await expect(field).not.toHaveValue('P25 microphone')
    await field.fill('P24 microphone')
    await field.press('Enter')
    await page.goto('/?reload=nearby' + url.slice(1))
    for (const [name, at, db] of [['P25 microphone', c, 70.1], ['P24 microphone', a, 68.8]] as const) {
      await search.click()
      await rows.getByRole('button', { name, exact: true }).click()
      await answer(at, db)
      await expect(field).toHaveValue(name)
    }
    await search.click()
    if (!phone) await rows.filter({hasText:'P25 microphone'}).hover()
    await rows.getByRole('button', { name: 'Forget P25 microphone' }).click()
    await expect(rows).toHaveCount(1)
    await expect(rows).toContainText('P24 microphone')
    await expect(rows).toContainText('68.8 dB')
  })

  test('history keeps the level of the exact point it reopens', async ({ page }) => {
    await installHermeticMap(page, POINT)
    const url = mapUrl(POINT) + '&m=lden'
    await page.goto(url)
    const search = page.getByRole('combobox')
    const option = page.getByRole('option')
    const open = page.getByTestId('open-place')
    const first = { lat: 50.554111, lng: 16.798389 }, second = { lat: 50.554111, lng: 16.798194 }
    async function select(at: typeof first, count: number) {
      await search.fill(`${at.lat}, ${at.lng}`)
      await option.click()
      await expect.poll(() => popupRequests(page)).toHaveLength(count)
      expect((await popupRequests(page)).at(-1)).toEqual(at)
    }
    async function answer(at: typeof first, db: number) {
      await sendPopupLine(page, popupUpdate(1, false, at.lat, at.lng, db))
      await expect(open).toContainText(`${db.toFixed(1)} dB`)
    }
    await select(first, 1)
    await answer(first, 59)
    await select(second, 2)
    await expect(open).not.toContainText('59.0 dB')
    await answer(second, 75.8)
    await search.click()
    await expect(option).toHaveCount(1)
    await expect(option).toContainText('59.0 dB')
    await search.press('Escape')

    const field = open.getByTestId('place-title')
    await field.fill('Beside the road')
    await field.press('Enter')
    await select(first, 3)
    await answer(first, 59)
    await page.goto('/?reload=history'+url.slice(1))
    await search.click()
    await expect(option).toContainText('Beside the road')
    await expect(option).toContainText('75.8 dB')
    await option.getByRole('button', { name: 'Beside the road', exact: true }).click()
    await expect.poll(() => popupRequests(page)).toEqual([second])
    await answer(second, 75.8)
  })

  test('search results join the field; selecting and opening elsewhere never reopen the list', async ({ page }) => {
    await installHermeticMap(page, POINT)
    const at = { lat: POINT.lat + 0.001, lng: POINT.lng + 0.001 }
    await page.route('**/api/search?**', route => route.fulfill({ json: [
      { display_name: 'Selected address', secondary: 'District, Country', lat: at.lat, lon: at.lng },
      { display_name: 'Another address', secondary: 'District, Country', lat: at.lat + 0.001, lon: at.lng },
    ] }))
    await page.goto(mapUrl(POINT))
    const search = page.getByRole('combobox')
    await search.fill('address')
    const list = page.getByRole('listbox')
    await expect(page.getByRole('option')).toHaveCount(2)
    const fieldBox = (await search.boundingBox())!, listBox = (await list.boundingBox())!
    expect(Math.abs(fieldBox.x - listBox.x)).toBeLessThanOrEqual(1)
    expect(Math.abs(fieldBox.width - listBox.width)).toBeLessThanOrEqual(1)
    expect(listBox.y - fieldBox.y - fieldBox.height).toBeLessThanOrEqual(1)
    await page.screenshot({ path: test.info().outputPath('search-results.png') })
    await page.getByRole('option').first().click()
    await expect.poll(() => popupRequests(page)).toEqual([at])
    await expect(list).toHaveCount(0)
    await expect(search).not.toBeFocused()
    await expect(search).toHaveAttribute('placeholder', 'Search another place…')
    const chosen = page.getByTestId('open-place'), chosenBox = (await chosen.boundingBox())!
    expect(Math.abs(chosenBox.width - fieldBox.width)).toBeLessThanOrEqual(1)
    expect(chosenBox.y - fieldBox.y - fieldBox.height).toBeLessThanOrEqual(1)
    await chosen.locator('svg').first().click()
    await expect(list).toHaveCount(0)
    await expect(search).not.toBeFocused()
    const map = await canvasCenter(page)
    await page.mouse.click(map.x - 70, map.y - 150)
    await expect.poll(() => popupRequests(page)).toHaveLength(2)
    await expect(list).toHaveCount(0)
    await page.screenshot({ path: test.info().outputPath('selected-place.png') })
  })

  test('a name typed a key every 160 ms is searched at most 5 times a second, the whole name last', async ({ page }) => {
    await installHermeticMap(page, POINT)
    await page.route('**/api/search?**', route => route.fulfill({ json: [
      { display_name: 'Mitte', secondary: 'Dresden, Germany', lat: POINT.lat, lon: POINT.lng },
    ] }))
    // The searches timed on the page's own paused clock: on a loaded machine the keys arrive late and hide the pace.
    await page.addInitScript(() => {
      const searched: { at: number; query: string | null }[] = []
      Object.assign(window, { searched })
      const fetchBeforeRecording = window.fetch.bind(window)
      window.fetch = (input: RequestInfo | URL, init?: RequestInit) => {
        const url = new URL(String(input), location.href)
        if (url.pathname === '/api/search') searched.push({ at: Date.now(), query: url.searchParams.get('q') })
        return fetchBeforeRecording(input, init)
      }
    })
    await page.clock.install()
    await page.goto(mapUrl(POINT))
    await page.getByRole('combobox').click()
    await page.clock.pauseAt(Date.now() + 1000)
    const name = 'Dresden Mitte'
    for (const key of name) {
      await page.keyboard.type(key)
      await page.clock.runFor(160)
    }
    await page.clock.runFor(1000)
    await expect(page.getByRole('option')).toContainText('Dresden, Germany')
    const searched = await page.evaluate(() => (window as unknown as { searched: { at: number; query: string | null }[] }).searched)
    // The server answers a client's 6th search within a second with 429, which the list showed as no suggestion.
    const times = searched.map(request => request.at)
    const busiestSecond = Math.max(...times.map(start => times.filter(at => at >= start && at < start + 1000).length))
    expect(busiestSecond).toBeLessThanOrEqual(5)
    expect(searched.at(-1)?.query).toBe(name)
  })
})
