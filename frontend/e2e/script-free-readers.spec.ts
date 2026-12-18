// A reader that runs no script (a crawler, an AI assistant, a link preview) finds the About pages from
// the map's address, and llms.txt names every page the site serves.
import { expect, test } from '@playwright/test'
import { SITE_ORIGIN } from '../src/lib/page-paths'
import { PHONE } from './support'

for (const device of ['desktop', 'phone'] as const) test.describe(device, () => {
  test.use({ javaScriptEnabled: false, ...(device === 'phone' ? PHONE : {}) })

  test('without script the map\'s address leads to About', async ({ page }, info) => {
    await page.goto('/')
    const about = page.getByRole('link', { name: 'About quietmap.org' })
    await expect(about).toBeVisible()
    await page.screenshot({ path: info.outputPath(`no-script-${device}.png`) })
    await about.click()
    await expect(page).toHaveURL(/\/about$/)
    await expect(page.getByRole('heading', { level: 1 })).toHaveText('quietmap.org')
  })
})

test('llms.txt lists every page the site serves', async ({ request }) => {
  const response = await request.get('/llms.txt')
  expect(response.status()).toBe(200)
  expect(response.headers()['content-type']).toMatch(/^text\/plain/)
  const listed = Array.from((await response.text()).matchAll(/\]\((https:[^)]*)\)/g), match => match[1])
  const served = (await (await request.get('/pages.json')).json() as string[]).map(path => SITE_ORIGIN + path)
  expect(listed.sort()).toEqual(served.sort())
})
