// A page that fails to draw, in a real browser: a page left open while the map was updated asks for a
// part the update removed (the detailed calculation's). Instead of an empty page the visitor reads that
// something went wrong and can reload, the error goes to the map's server, and the reload opens the same
// place with what was open. A take running at that moment ends and waits in the browser, so the reload
// loses nothing: the take is sent and listed after it.
import { expect, test, type Page } from '@playwright/test'
import { popupUpdate } from './answers'
import { signedInMap } from './media-server'
import { FIXTURE_DB, PHONE, POINT, canvasCenter, installHermeticMap, mapUrl, openPoint, popupRequests, sendPopupLine } from './support'

/** The detailed calculation's part, which a map updated since the page opened no longer has. */
const REMOVED_PART = '**/assets/CalculationDetails-*.js'

/** The reports of what failed that the page sends to the map's server. */
async function errorReports(page: Page) {
  const reports: { message: string, stack: string, page: string }[] = []
  await page.route('**/api/error-report', route => {
    reports.push(route.request().postDataJSON())
    return route.fulfill({ status: 204 })
  })
  return reports
}

/** The takes and photos waiting in the browser's IndexedDB to be sent (lib/pending-uploads.ts). */
const waitingInBrowser = (page: Page) => page.evaluate(() => new Promise<number>((resolve, reject) => {
  const open = indexedDB.open('quietmap-media')
  open.onerror = () => reject(open.error)
  open.onsuccess = () => {
    const count = open.result.transaction('uploads').objectStore('uploads').count()
    count.onsuccess = () => {
      open.result.close()
      resolve(count.result)
    }
  }
}))

test('desktop: a part the map no longer has shows a message and a reload, which opens the same place', async ({ page }) => {
  await installHermeticMap(page, POINT)
  const reports = await errorReports(page)
  await page.route(REMOVED_PART, route => route.fulfill({ status: 404 }))
  await page.goto(mapUrl(POINT))
  const { x, y } = await canvasCenter(page)
  await page.mouse.click(x, y)
  await expect.poll(() => popupRequests(page)).toHaveLength(1)
  await sendPopupLine(page, popupUpdate(1, false, POINT.lat, POINT.lng, FIXTURE_DB))
  await page.locator('[data-testid="calculation-toggle"]:visible').click()

  await expect(page.getByRole('heading', { name: 'Something went wrong.' })).toBeVisible()
  const reload = page.getByRole('button', { name: 'Reload' })
  await expect(reload).toBeVisible()
  await page.screenshot({ path: test.info().outputPath('failure-desktop.png') })
  await expect.poll(() => reports.length).toBe(1)
  expect(reports[0].message).toContain('CalculationDetails')
  expect(reports[0].stack).not.toBe('')
  expect(reports[0].page).toBe('/')

  // The reload loads the map as it is now at the same address: the place, its calculation open.
  await page.unroute(REMOVED_PART)
  await reload.click()
  await expect.poll(() => popupRequests(page)).toHaveLength(1)
  await sendPopupLine(page, popupUpdate(1, false, POINT.lat, POINT.lng, FIXTURE_DB))
  await expect(page.locator('[data-testid="calculation"]:visible')).toBeVisible()
})

test.describe('phone', () => {
  test.use({ ...PHONE, permissions: ['microphone'], colorScheme: 'dark' })

  test('a take running when the page fails ends and waits in the browser; the reload sends and lists it', async ({ page }) => {
    const { sent, reach } = await signedInMap(page, { reachable: false })
    const reports = await errorReports(page)
    await page.route(REMOVED_PART, route => route.fulfill({ status: 404 }))
    const row = await openPoint(page)
    await expect.poll(() => popupRequests(page)).toHaveLength(1)
    const [tapped] = await popupRequests(page)
    await sendPopupLine(page, popupUpdate(1, false, tapped.lat, tapped.lng, FIXTURE_DB))
    const media = page.getByTestId('place-media')
    await row.getByRole('button', { name: 'Record the sound here' }).tap()
    await media.getByRole('button', { name: 'OK, record' }).tap()
    await expect(media.getByTestId('recording-time')).toHaveText('0:01')
    await page.getByTestId('mobile-detail-sheet').getByTestId('calculation-toggle').tap()

    const reload = page.getByRole('button', { name: 'Reload' })
    await expect(reload).toBeVisible()
    await page.screenshot({ path: test.info().outputPath('failure-phone-dark.png') })
    await expect.poll(() => reports.length).toBe(1)
    // The take ended with the page; the map not reached, it waits in the browser.
    await expect.poll(() => sent.length).toBeGreaterThanOrEqual(1)
    expect(sent[0].about.details.ended).toBe('stopped')
    await expect.poll(() => waitingInBrowser(page)).toBe(1)

    reach()
    await page.unroute(REMOVED_PART)
    await reload.tap()
    await expect(page.getByTestId('place-media').getByTestId('media-item')).toHaveCount(1)
    expect(sent.every(each => each.id === sent[0].id && each.body.equals(sent[0].body))).toBe(true)
  })
})
