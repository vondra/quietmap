// Where /?record sends a visitor whose position or microphone is refused, as Chrome on Android tells it: in
// Chrome itself, a Custom Tab too, to the icon beside the address, with no link to Chrome, which would
// only load the page again; in the map opened from the phone's home screen, which shows no address, to
// the browser's settings; and where the phone keeps the microphone from a browser that allows it to the
// map, to the phone's settings (a tester's Pixel 9a in Chrome 158, 17 and 18 December 2026).
import { expect, test } from '@playwright/test'
import { signedInMap } from './media-server'
import { CHROME_BRANDS, PHONE, RECORD_LINK, STANDING, brandsNamed, canvasCenter, microphone, microphoneAsSet, setForTheMap, startRecording, stop } from './support'

const shot = (name: string) => ({ path: test.info().outputPath(`${name}.png`) })
/** A phone, and a tablet's width in its landscape, both Chrome on Android. */
const SCREENS = { phone: PHONE, wide: { ...PHONE, viewport: { width: 1280, height: 720 }, isMobile: false } }

for (const [screen, device] of Object.entries(SCREENS)) {
  test.describe(`Chrome on Android, on a ${screen} screen`, () => {
    test.describe('the position and the microphone blocked for the map', () => {
      test.use(device)

      test('each refusal says where to allow it, the icon beside the address, and offers no way out', async ({ page }) => {
        await brandsNamed(page, CHROME_BRANDS)
        await microphoneAsSet(page)
        await setForTheMap(page, 'geolocation', 'denied')
        await signedInMap(page, { signedIn: false })
        await page.goto(RECORD_LINK)
        const here = page.getByTestId('record-here')
        await expect(here.getByRole('alert')).toHaveText('The position is not allowed for the map: allow it at the icon beside the address.')
        await expect(here.getByRole('link')).toHaveCount(0)
        await page.screenshot(shot(`chrome-position-blocked-${screen}`))
        await setForTheMap(page, 'microphone', 'denied')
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
        await brandsNamed(page, CHROME_BRANDS)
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

test.describe('Chrome on Android, the map opened from the phone\'s home screen', () => {
  test.use(PHONE)

  test('the position blocked: the browser\'s settings, there being no address', async ({ page }) => {
    await brandsNamed(page, CHROME_BRANDS)
    // Shown as an app, as the manifest asks.
    await page.addInitScript(() => {
      const matches = window.matchMedia.bind(window)
      window.matchMedia = query => query.startsWith('(display-mode:') ? { matches: query === '(display-mode: standalone)' } as MediaQueryList : matches(query)
    })
    await setForTheMap(page, 'geolocation', 'denied')
    await signedInMap(page, { signedIn: false })
    await page.goto(RECORD_LINK)
    const here = page.getByTestId('record-here')
    await expect(here.getByRole('alert')).toHaveText("The position is not allowed for the map: allow it in the browser's settings.")
    await expect(here.getByRole('link')).toHaveCount(0)
    await page.screenshot(shot('chrome-home-screen-position-blocked-phone'))
  })
})
