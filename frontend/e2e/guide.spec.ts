// A visitor reaches the Guide from About, opens its newest guide, sees its picture and when it was
// published, and follows its first link into the map, which opens that place.
import { expect, test } from '@playwright/test'
import { installHermeticMap, PHONE, POINT, popupRequests } from './support'

const DATE = String.raw`\d{1,2} [A-Z][a-z]+ \d{4}`

for (const device of ['desktop', 'phone'] as const) test.describe(device, () => {
  if (device === 'phone') test.use(PHONE)

  test('from About to a guide, its picture and date, and into the map at its place', async ({ page }, info) => {
    await installHermeticMap(page, POINT)
    await page.goto('/about')
    await page.getByRole('link', { name: 'Quiet Map Guide', exact: true }).click()
    await expect(page).toHaveURL(/\/guide$/)
    await expect(page).toHaveTitle('Quiet Map Guide - quietmap.org')
    await expect(page.getByRole('heading', { level: 1 })).toHaveText('Quiet Map Guide')
    await expect(page.locator('link[rel="canonical"]')).toHaveAttribute('href', 'https://quietmap.org/guide')
    await page.screenshot({ path: info.outputPath(`guide-index-${device}.png`), fullPage: true })

    const first = page.locator('main li a[href^="/guide/"]:not([tabindex])').first()
    const title = (await first.textContent())!
    await first.click()
    await expect(page).toHaveURL(/\/guide\/[a-z0-9-]+$/)
    await expect(page).toHaveTitle(`${title} - quietmap.org`)
    await expect(page.locator('link[rel="canonical"]')).toHaveAttribute('href', `https://quietmap.org${new URL(page.url()).pathname}`)
    await expect(page.getByText(new RegExp(`^Published ${DATE}( · Updated ${DATE})?$`))).toBeVisible()
    await expect(page.getByRole('navigation').getByRole('link', { name: 'Quiet Map Guide', exact: true })).toHaveAttribute('href', '/guide')
    const picture = page.locator('.about-prose img').first()
    await picture.scrollIntoViewIfNeeded()
    await expect.poll(() => picture.evaluate((image: HTMLImageElement) => image.complete && image.naturalWidth)).toBeGreaterThan(0)
    await page.screenshot({ path: info.outputPath(`guide-${device}.png`), fullPage: true })

    const toMap = page.locator('.about-prose a[href^="/#"]').first()
    const [lat, lng] = new URLSearchParams((await toMap.getAttribute('href'))!.split('#')[1]).get('d')!.split(',').map(Number)
    await toMap.click()
    await expect(page.locator('canvas.maplibregl-canvas')).toBeVisible()
    await expect.poll(() => popupRequests(page)).toHaveLength(1)
    const [asked] = await popupRequests(page)
    expect(asked.lat).toBeCloseTo(lat, 5)
    expect(asked.lng).toBeCloseTo(lng, 5)
  })
})
