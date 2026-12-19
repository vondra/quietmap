// Where /?record sends a visitor whose position or microphone is refused, as Chrome on Android tells it: in
// Chrome itself, a Custom Tab too, to the icon beside the address, with no link to Chrome, which would
// only load the page again (a tester's Pixel 9a in Chrome 158, 17 and 18 December 2026).
import { expect, test, type Page } from '@playwright/test'
import { signedInMap } from './media-server'
import { PHONE, RECORD_LINK, blockedForTheMap, canvasCenter, microphone, microphoneAsSet } from './support'

const shot = (name: string) => ({ path: test.info().outputPath(`${name}.png`) })
/** A phone, and a tablet's width in its landscape, both Chrome on Android. */
const SCREENS = { phone: PHONE, wide: { ...PHONE, viewport: { width: 1280, height: 720 }, isMobile: false } }
/** As Chrome on Android, in its tab or a Custom Tab: it names its brand, which the test browser does not. */
const asChrome = (page: Page) => page.addInitScript(() => {
  const brands = [{ brand: 'Chromium', version: '158' }, { brand: 'Google Chrome', version: '158' }, { brand: 'Not.A/Brand', version: '99' }]
  Object.defineProperty(Navigator.prototype, 'userAgentData', { get: () => ({ brands, mobile: true, platform: 'Android', getHighEntropyValues: async () => ({}) }) })
})

for (const [screen, device] of Object.entries(SCREENS)) {
  test.describe(`Chrome on Android, on a ${screen} screen`, () => {
    test.describe('the position and the microphone blocked for the map', () => {
      test.use(device)

      test('each refusal says where to allow it, the icon beside the address, and offers no way out', async ({ page }) => {
        await asChrome(page)
        await microphoneAsSet(page)
        await signedInMap(page, { signedIn: false })
        await page.goto(RECORD_LINK)
        const here = page.getByTestId('record-here')
        await expect(here.getByRole('alert')).toHaveText('The position is not allowed for the map: allow it at the icon beside the address.')
        await expect(here.getByRole('link')).toHaveCount(0)
        await page.screenshot(shot(`chrome-position-blocked-${screen}`))
        await blockedForTheMap(page, 'microphone')
        const { x, y } = await canvasCenter(page)
        await page.touchscreen.tap(x, y)
        await microphone(page).tap()
        const media = page.getByTestId('place-media')
        await expect(media.getByRole('alert')).toHaveText('The microphone is not allowed for the map: allow it at the icon beside the address.')
        await expect(media.getByRole('link')).toHaveCount(0)
        await page.screenshot(shot(`chrome-microphone-blocked-${screen}`))
      })
    })
  })
}
