// The address that records where the visitor stands, /?record, which the map added to a phone's home
// screen opens, in a real browser with Chromium's fake microphone and position, the server mocked: on an
// iPhone's and a Pixel's screen, signed in or out, it opens the place where the phone stands with no take
// started, and one tap records there until Stop; a position refused or too coarse is told and the map stays as
// it is. A desktop opens the address as any link.
import { readFileSync } from 'node:fs'
import { expect, test } from '@playwright/test'
import { signedInMap } from './media-server'
import { IPHONE, PHONE, POINT, popupRequests } from './support'

/** Where the installed map starts (public/manifest.webmanifest). */
const START = JSON.parse(readFileSync(new URL('../public/manifest.webmanifest', import.meta.url), 'utf8')).start_url as string

const STANDING = { latitude: POINT.lat, longitude: POINT.lng, accuracy: 8 }
const shot = (name: string) => ({ path: test.info().outputPath(`${name}.png`) })

test.describe('phone', () => {
  test.use({ ...PHONE, permissions: ['microphone', 'geolocation'], geolocation: STANDING })

  test('signed in, one tap records where the phone stands until Stop and keeps it with the account', async ({ page, context }) => {
    test.setTimeout(120_000)
    // How often the page asks where the phone stands: once, whatever the page draws anew.
    await page.addInitScript(() => {
      const watch = navigator.geolocation.watchPosition.bind(navigator.geolocation)
      const asked = window as unknown as { positionWatches: number }
      asked.positionWatches = 0
      navigator.geolocation.watchPosition = (...given) => {
        asked.positionWatches++
        return watch(...given)
      }
    })
    const { sent, holdMe } = await signedInMap(page)
    // The session answers after the card shows, as it may at the start.
    const releaseSession = holdMe()
    // A phone's fixes wander: each a few metres from the last.
    let fixes = 0
    const wander = setInterval(() => {
      fixes++
      void context.setGeolocation({ ...STANDING, latitude: POINT.lat + 0.00004 * Math.sin(fixes), longitude: POINT.lng + 0.00006 * Math.cos(fixes) }).catch(() => {})
    }, 300)
    try {
      await page.goto('/?record')
      const here = page.getByTestId('record-here')
      const button = here.getByRole('button', { name: 'Record here' })
      await expect(button).toBeVisible()
      await expect(here).toContainText('It records until Stop.')
      // Before the session is known the word on takes without an account is said; signed in, it goes.
      await expect(here.getByTestId('without-account-note')).toBeVisible()
      releaseSession()
      await expect(here.getByTestId('without-account-note')).toHaveCount(0)
      await expect(page.getByTestId('open-place')).toBeVisible()
      // The word left the address: a reload or a copied link does not record again.
      expect(new URL(page.url()).search).toBe('')
      await page.screenshot(shot('record-here-phone'))
      // The button stays, at the place first opened: found again whenever the field under the search
      // was drawn anew (it is, for each place), the position opened another place a few metres off,
      // which drew the field anew, and so on; a take that had begun ended with the place it began at.
      const placeOpened = new URL(page.url()).hash
      for (let look = 0; look < 16; look++) {
        await page.waitForTimeout(250)
        expect(await button.isVisible(), `the button at look ${look}`).toBe(true)
      }
      expect(new URL(page.url()).hash).toBe(placeOpened)
      expect(await page.evaluate(() => (window as unknown as { positionWatches: number }).positionWatches)).toBe(1)
      await button.tap()
      const media = page.getByTestId('place-media')
      // It counts up, with no end of its own: the visitor stops it.
      await expect(media.getByTestId('recording-time')).toHaveText(/^0:0[2-9]$/, { timeout: 15_000 })
      await expect(here).toHaveCount(0)
      await page.screenshot(shot('recording-here-phone'))
      await media.getByRole('button', { name: 'Stop' }).tap()
      await expect(media.getByTestId('media-item')).toHaveCount(1, { timeout: 60_000 })
      await page.screenshot(shot('kept-here-phone'))
    } finally {
      clearInterval(wander)
    }
    expect(sent).toHaveLength(1)
    const [take] = sent
    expect(take.about.lat).toBeCloseTo(POINT.lat, 3)
    expect(take.about.lng).toBeCloseTo(POINT.lng, 3)
    expect(take.body.readUInt32LE(40) / 2 / take.body.readUInt32LE(24)).toBeGreaterThan(1)
    expect(take.about.details).toMatchObject({ ended: 'stopped' })
  })

  test('a microphone refused at the first tap leaves the button for the next', async ({ page }) => {
    // The first ask is refused as a phone's own question still open refuses it; the next comes.
    await page.addInitScript(() => {
      const ask = navigator.mediaDevices.getUserMedia.bind(navigator.mediaDevices)
      const refused = window as unknown as { microphoneRefusals: number }
      refused.microphoneRefusals = 1
      navigator.mediaDevices.getUserMedia = async constraints => {
        if (refused.microphoneRefusals-- <= 0) return ask(constraints)
        await new Promise(resolve => setTimeout(resolve, 1500))
        throw new DOMException('Permission denied', 'NotAllowedError')
      }
    })
    await signedInMap(page)
    await page.goto('/?record')
    const button = page.getByTestId('record-here').getByRole('button', { name: 'Record here' })
    await button.tap()
    await expect(page.getByText('The microphone is not allowed for the map')).toBeVisible()
    await expect(button).toBeVisible()
    await button.tap()
    await expect(page.getByTestId('place-media').getByTestId('recording-time')).toHaveText(/^0:\d\d$/)
    await expect(page.getByTestId('record-here')).toHaveCount(0)
  })
})

for (const [name, phone] of Object.entries({ iPhone: IPHONE, Pixel: PHONE })) {
  test.describe(`${name}, signed out`, () => {
    test.use({ ...phone, permissions: ['microphone', 'geolocation'], geolocation: STANDING })

    test('the installed map opens at the place where the phone stands, ready to record, with no take started', async ({ page }) => {
      await page.addInitScript(() => {
        const ask = navigator.mediaDevices.getUserMedia.bind(navigator.mediaDevices)
        const asked = window as unknown as { microphoneAsked: number }
        asked.microphoneAsked = 0
        navigator.mediaDevices.getUserMedia = constraints => {
          asked.microphoneAsked++
          return ask(constraints)
        }
      })
      await signedInMap(page, { signedIn: false })
      await page.goto(START)
      await expect.poll(() => popupRequests(page)).toEqual([{ lat: POINT.lat, lng: POINT.lng }])
      const here = page.getByTestId('record-here')
      await expect(here.getByRole('button', { name: 'Record here' })).toBeVisible()
      await expect(page.getByTestId('open-place')).toBeVisible()
      await expect(page.getByTestId('recording-time')).toHaveCount(0)
      expect(await page.evaluate(() => (window as unknown as { microphoneAsked: number }).microphoneAsked)).toBe(0)
      await page.screenshot(shot(`start-${name}`))
    })

    test('a place in the address that does not parse does not stop the start', async ({ page }) => {
      await signedInMap(page, { signedIn: false })
      await page.goto(`${START}#d=not,a-place`)
      await expect.poll(() => popupRequests(page)).toEqual([{ lat: POINT.lat, lng: POINT.lng }])
    })

    test.describe('with the camera flying', () => {
      test.use({ contextOptions: { reducedMotion: 'no-preference' } })

      test('Record here closed while the map flies to the phone opens nothing', async ({ page }) => {
        await signedInMap(page, { signedIn: false })
        await page.goto(START)
        const here = page.getByTestId('record-here')
        await expect(here).toContainText('Finding where you stand')
        await here.getByRole('button', { name: 'Close' }).tap()
        await page.waitForTimeout(2500)
        expect(await popupRequests(page)).toEqual([])
      })
    })

    test('a place the address names is the one it opens, not where the phone stands', async ({ page }) => {
      await signedInMap(page, { signedIn: false })
      const named = { lat: POINT.lat + 0.002, lng: POINT.lng }
      await page.goto(`${START}#lat=${named.lat}&lng=${named.lng}&z=14&d=${named.lat},${named.lng}`)
      await expect.poll(() => popupRequests(page)).toEqual([named])
      await expect(page.getByTestId('open-place')).toBeVisible()
      // The phone's position, found at once here, had it been asked for, would have opened by now.
      await page.waitForTimeout(1500)
      expect(await popupRequests(page)).toEqual([named])
      await expect(page.getByTestId('record-here')).toHaveCount(0)
    })
  })
}

test.describe('phone without its position', () => {
  test.use({ ...PHONE, permissions: ['microphone'] })

  test('a position refused is told, and the map stays for the place\'s own microphone', async ({ page }) => {
    await signedInMap(page)
    await page.goto('/?record')
    const here = page.getByTestId('record-here')
    await expect(here).toHaveText('The map may not know where you stand. Open your place on the map and record with its microphone.')
    await expect(page.getByRole('button', { name: 'Record here' })).toHaveCount(0)
    await page.screenshot(shot('record-here-refused-phone'))
    await here.getByRole('button', { name: 'Close' }).tap()
    await expect(here).toHaveCount(0)
  })

  test('a position known only to 500 m is told after the phone was given 20 s to find a better one', async ({ page, context }) => {
    await context.grantPermissions(['microphone', 'geolocation'])
    await context.setGeolocation({ ...STANDING, accuracy: 500 })
    await signedInMap(page)
    // The 20 s pass on the page's clock.
    await page.clock.install()
    await page.goto('/?record')
    const here = page.getByTestId('record-here')
    await expect(here).toHaveText('Finding where you stand…')
    // The 20 s count from the phone's first answer.
    await page.waitForTimeout(1500)
    await page.clock.fastForward(20_000)
    await expect(here).toHaveText('Your position is known only to within 500 m. Open your place on the map and record with its microphone.')
    await page.screenshot(shot('record-here-coarse-phone'))
  })

  test('a position that comes after the browser\'s own wait passed, the question still open, is taken', async ({ page }) => {
    // The browser says after 20 s that it has none, as some do with their question unanswered; the
    // visitor allows it and the phone answers at 25 s.
    await page.addInitScript(([latitude, longitude]) => {
      navigator.geolocation.watchPosition = (found, failed) => {
        setTimeout(() => failed?.({ code: 3, PERMISSION_DENIED: 1, POSITION_UNAVAILABLE: 2, TIMEOUT: 3, message: 'late' }), 20_000)
        setTimeout(() => found({ coords: { latitude, longitude, accuracy: 8 } } as GeolocationPosition), 25_000)
        return 1
      }
    }, [POINT.lat, POINT.lng])
    await signedInMap(page)
    await page.clock.install()
    await page.goto('/?record')
    const here = page.getByTestId('record-here')
    await expect(here).toHaveText('Finding where you stand…')
    await page.clock.fastForward(20_000)
    await expect(here).toHaveText('Finding where you stand…')
    await page.clock.fastForward(5_000)
    await expect(here.getByRole('button', { name: 'Record here' })).toBeVisible()
  })

  test('a position known to 35 m, as indoors, is taken after the 20 s and said with the button', async ({ page, context }) => {
    await context.grantPermissions(['microphone', 'geolocation'])
    await context.setGeolocation({ ...STANDING, accuracy: 35 })
    await signedInMap(page)
    await page.clock.install()
    await page.goto('/?record')
    const here = page.getByTestId('record-here')
    await expect(here).toHaveText('Finding where you stand…')
    await page.waitForTimeout(1500)
    await page.clock.fastForward(20_000)
    await expect(here.getByRole('button', { name: 'Record here' })).toBeVisible()
    await expect(here).toContainText('Your position is known to within 35 m.')
  })
})

test.describe('desktop', () => {
  test.use({ permissions: ['microphone', 'geolocation'], geolocation: STANDING })

  test('a desktop, which has no microphone button, opens the address as any link', async ({ page }) => {
    await signedInMap(page)
    const account = page.waitForResponse(response => new URL(response.url()).pathname === '/api/me')
    await page.goto('/?record')
    await account
    await expect(page.locator('canvas.maplibregl-canvas')).toBeVisible()
    await expect(page.getByTestId('record-here')).toHaveCount(0)
    await expect(page.getByTestId('open-place')).toHaveCount(0)
    await page.screenshot(shot('record-here-desktop'))
  })
})
