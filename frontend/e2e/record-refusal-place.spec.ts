// Where /?record sends a visitor whose position or microphone is refused, as Chrome on Android tells it: in
// Chrome itself, a Custom Tab too, to the icon beside the address, with no link to Chrome, which would
// only load the page again; and where the phone keeps the microphone from a browser that allows it to the
// map, to the phone's settings (a tester's Pixel 9a in Chrome 158, 17 and 18 December 2026).
import { expect, test, type Page } from '@playwright/test'
import { signedInMap } from './media-server'
import { PHONE, RECORD_LINK, STANDING, blockedForTheMap, canvasCenter, microphone, microphoneAsSet, startRecording, stop } from './support'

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

    test.describe('the microphone allowed for the map, the phone keeping it from Chrome', () => {
      test.use({ ...device, permissions: ['geolocation', 'microphone'], geolocation: STANDING })

      test('the tap says where to allow it, the phone\'s settings; allowed there, the next tap records', async ({ page }) => {
        await asChrome(page)
        // Refused all the same at the first tap (the Pixel's after 10.6 s); allowed in the phone's settings before the next.
        await page.addInitScript(() => {
          const ask = navigator.mediaDevices.getUserMedia.bind(navigator.mediaDevices)
          let refusals = 1
          navigator.mediaDevices.getUserMedia = async constraints => {
            if (refusals-- > 0) throw new DOMException('Permission denied', 'NotAllowedError')
            return ask(constraints)
          }
        })
        await signedInMap(page, { signedIn: false })
        await page.goto(RECORD_LINK)
        await microphone(page).tap()
        const media = page.getByTestId('place-media')
        await expect(media.getByRole('alert')).toHaveText("The microphone is not allowed for this browser: allow it in the phone's settings.")
        await expect(media.getByRole('link')).toHaveCount(0)
        await page.screenshot(shot(`phone-keeps-microphone-${screen}`))
        await startRecording(page)
        await expect(media.getByRole('alert')).toHaveCount(0)
        await stop(page)
      })
    })
  })
}
