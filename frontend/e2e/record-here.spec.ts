// The address that records where the visitor stands, /?record, in a real browser with Chromium's fake
// microphone and position, the server mocked: on a phone, signed in, it opens the place where the phone
// stands and one tap records 30 s there, kept with the account; signed out, it leads to the sign-in,
// whose link comes back to it; a position refused or too coarse is told and the map stays as it is. A
// desktop opens the address as any link.
import { expect, test } from '@playwright/test'
import { ACCOUNT, json, signedInMap } from './media-server'
import { PHONE, POINT } from './support'

const STANDING = { latitude: POINT.lat, longitude: POINT.lng, accuracy: 8 }
const shot = (name: string) => ({ path: test.info().outputPath(`${name}.png`) })

test.describe('phone', () => {
  test.use({ ...PHONE, permissions: ['microphone', 'geolocation'], geolocation: STANDING })

  test('signed in, one tap records 30 s where the phone stands and keeps it with the account', async ({ page }) => {
    // The take lasts its 30 s of samples, which the page's clock cannot hasten.
    test.setTimeout(90_000)
    const { sent } = await signedInMap(page)
    await page.goto('/?record')
    const here = page.getByTestId('record-here')
    await expect(here.getByRole('button', { name: 'Record here' })).toBeVisible()
    await expect(here).toContainText('It records 30 seconds, voices nearby too.')
    await expect(page.getByTestId('open-place')).toBeVisible()
    // The word left the address: a reload or a copied link does not record again.
    expect(new URL(page.url()).search).toBe('')
    await page.screenshot(shot('record-here-phone'))
    await here.getByRole('button', { name: 'Record here' }).tap()
    const media = page.getByTestId('place-media')
    await expect(media.getByTestId('recording-time')).toHaveText(/^0:[0-2]\d left$/)
    await expect(here).toHaveCount(0)
    await page.screenshot(shot('recording-here-phone'))
    await expect(media.getByTestId('media-item')).toHaveCount(1, { timeout: 60_000 })
    await page.screenshot(shot('kept-here-phone'))
    const [take] = sent
    expect(take.about.lat).toBeCloseTo(POINT.lat, 6)
    expect(take.about.lng).toBeCloseTo(POINT.lng, 6)
    expect(take.body.readUInt32LE(40) / 2 / take.body.readUInt32LE(24)).toBe(30)
    expect(take.about.details).toMatchObject({ ended: 'limit' })
  })

  test('signed out, it leads to the sign-in, whose link comes back to record here', async ({ page }) => {
    const { signIn } = await signedInMap(page, { signedIn: false })
    await page.route('**/api/auth/link', route => json(route, { email: ACCOUNT }))
    await page.route('**/api/auth/link/use', route => route.fulfill({ status: 204 }))
    await page.goto('/?record')
    const here = page.getByTestId('record-here')
    await expect(here).toContainText('Sign in to record the sound where you stand.')
    await page.screenshot(shot('record-here-signed-out-phone'))
    await here.getByRole('button', { name: 'Sign in' }).tap()
    await expect(page.getByRole('textbox', { name: 'Sign in with your e-mail' })).toBeVisible()

    // The mailed link, opened in this browser, signs in and comes back to record here.
    signIn()
    await page.goto('/signin#a-token')
    await page.getByRole('button', { name: 'Sign in' }).tap()
    await expect(page.getByTestId('record-here').getByRole('button', { name: 'Record here' })).toBeVisible()
    expect(new URL(page.url()).pathname).toBe('/')
  })
})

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
    await page.clock.fastForward(20_000)
    await expect(here).toHaveText('Your position is known only to within 500 m. Open your place on the map and record with its microphone.')
    await page.screenshot(shot('record-here-coarse-phone'))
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
