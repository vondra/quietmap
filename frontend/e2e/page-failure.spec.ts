// A page that fails to draw, in a real browser: a page left open while the map was updated asks for a
// part the update removed (the detailed calculation's). Instead of an empty page the visitor reads that
// something went wrong and can reload, the error goes to the map's server, and the reload opens the same
// place with what was open. A take running at that moment ends and is kept in the browser before a Reload
// tapped at once goes, however slow the browser's storage; one the browser cannot keep is offered as a
// file first.
import { readFileSync } from 'node:fs'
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

/** A signed-in phone recording at the open place when the page fails: the take has run a second when
 *  the detailed calculation's part is found gone. */
async function failWhileRecording(page: Page) {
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
}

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

  test('a take running when the page fails is kept in the browser before a Reload tapped at once goes; then sent and listed', async ({ page }) => {
    const { sent, reach } = await signedInMap(page, { reachable: false })
    // The browser's storage takes 1.5 s to commit a take, as a phone's may with a minute of one.
    await page.addInitScript(() => {
      const put = IDBObjectStore.prototype.put
      IDBObjectStore.prototype.put = function (this: IDBObjectStore, ...args: Parameters<IDBObjectStore['put']>) {
        const request = put.apply(this, args)
        const until = performance.now() + 1500
        const busy = () => { if (performance.now() < until) this.count().onsuccess = busy }
        busy()
        return request
      }
    })
    await failWhileRecording(page)
    await page.getByRole('button', { name: 'Reload' }).tap()
    await expect(page.getByRole('button', { name: 'Saving your recording…' })).toBeDisabled()
    await page.screenshot({ path: test.info().outputPath('saving-phone-dark.png') })
    reach()
    await page.unroute(REMOVED_PART)
    // The reloaded page finds the take in the browser and sends it: the map has it.
    await expect(page.getByTestId('place-media').getByTestId('media-item')).toHaveCount(1)
    expect(sent.at(-1)!.about.details.ended).toBe('stopped')
    expect(sent.every(each => each.id === sent[0].id && each.body.equals(sent[0].body))).toBe(true)
  })

  test('a take this browser cannot keep is offered as a file before the page goes', async ({ page }) => {
    await page.addInitScript(() => Object.defineProperty(window, 'indexedDB', { get: () => undefined }))
    const reports = await errorReports(page)
    await signedInMap(page, { reachable: false })
    await failWhileRecording(page)
    const reload = page.getByRole('button', { name: 'Reload' })
    await expect(reload).toBeVisible()
    await page.screenshot({ path: test.info().outputPath('failure-phone-dark.png') })
    await expect.poll(() => reports.length).toBe(1)
    await reload.tap()
    await expect(page.getByText('This browser could not keep what you recorded until the map has it.')).toBeVisible()
    const file = page.getByRole('link', { name: /^quietmap-[0-9T-]+\.wav$/ })
    await page.screenshot({ path: test.info().outputPath('not-kept-phone-dark.png') })
    const [download] = await Promise.all([page.waitForEvent('download'), file.tap()])
    const wav = readFileSync(await download.path())
    expect([wav.toString('latin1', 0, 4), wav.toString('latin1', 8, 12)]).toEqual(['RIFF', 'WAVE'])
    expect(download.suggestedFilename()).toMatch(/^quietmap-\d{4}-\d\d-\d\dT\d\d-\d\d-\d\d\.wav$/)
    // Offered, the take holds the page no longer: Reload goes.
    await page.unroute(REMOVED_PART)
    await Promise.all([page.waitForEvent('load'), reload.tap()])
    await expect(page.getByTestId('open-place')).toBeVisible()
  })
})
