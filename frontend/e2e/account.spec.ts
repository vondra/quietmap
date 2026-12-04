// The optional sign-in in a real browser, the server mocked: a signed-out visitor finds it at the top
// right and under the history of places opened, and asks for a link; the mail's code typed there signs
// that page in, as a phone's app added to the Home Screen needs, the takes it sent without an account
// then claimed; the link's page signs in only at a press, and either way the browser's places are added
// only at the visitor's word, kept in the browser too; a signed-in visitor's names come from the account
// and go to it, the browser's own left as they were until signing out at the top right.
import { expect, test, type Page, type Route } from '@playwright/test'
import { popupUpdate } from './answers'
import { PHONE, POINT, installHermeticMap, mapUrl, openPoint, popupRequests, renameOpenPlace, sendPopupLine, swipeDown } from './support'

test.use(PHONE)

const ACCOUNT = 'owner@example.org'
const json = (route: Route, body: unknown, status = 200) =>
  route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) })

/** Seeds this browser's own places once, before the first document of the test. */
async function seedBrowserPlaces(page: Page, titles: object[], recent: object[] = []) {
  await page.addInitScript(([titles, recent]) => {
    if (sessionStorage.getItem('seeded')) return
    localStorage.setItem('quietmap.place-titles', JSON.stringify(titles))
    localStorage.setItem('quietmap.recent-places', JSON.stringify(recent))
    sessionStorage.setItem('seeded', '1')
  }, [titles, recent])
}

const storedTitles = (page: Page) => page.evaluate(() => JSON.parse(localStorage.getItem('quietmap.place-titles') ?? '[]'))

test('a named point keeps its completed level when sign-in resolves to a nearby history row', async ({ page }) => {
  await installHermeticMap(page, POINT)
  const first = { lat: 50.00505, lng: 21.959486 }
  const second = { lat: 50.0054, lng: 21.959947 }
  const door = { lat: 50.005264, lng: 21.959733 }
  const recent = [first, second].map((at, i) => ({
    ...at, place: null, openedAt: i, levels: { ...at, lden: i ? 66 : 68.8, sone: 10 },
  }))
  const identity = new Promise<Route>(resolve => { void page.route('**/api/me', resolve) })
  await page.route('**/api/places/title', route => json(route, { titles: [route.request().postDataJSON()] }))
  const saved: typeof recent[] = []
  await page.route('**/api/places/recent', route => {
    saved.push(route.request().postDataJSON().recent)
    return route.fulfill({ status: 204 })
  })
  await page.goto(mapUrl(POINT) + `&d=${door.lat},${door.lng}&m=lden`)
  await expect.poll(() => popupRequests(page)).toEqual([door])
  await sendPopupLine(page, popupUpdate(1, false, door.lat, door.lng, 70.1))
  await expect(page.getByTestId('noise-badge').filter({ visible: true })).toContainText('70.1 dB')
  await renameOpenPlace(page, 'Side door')
  await json(await identity, { email: ACCOUNT, titles: [], recent })
  await expect.poll(() => saved.at(-1)?.find(row => row.lat === second.lat)?.levels).toMatchObject({ ...door, lden: 70.1 })
  const history = saved.at(-1)!
  expect(history).toHaveLength(2)
  expect(history.find(row => row.lat === first.lat)?.levels).toMatchObject({ ...first, lden: 68.8 })
})

test('an account refresh after a failed level save shows the stored history and keeps the failure visible', async ({ page }) => {
  await installHermeticMap(page, POINT)
  const at = { lat: 50.554111, lng: 16.798389 }
  const recent = [{ ...at, place: 'Road microphone', openedAt: 1, levels: null }]
  let attempts = 0
  await page.route('**/api/me', route => json(route, { email: ACCOUNT, titles: [], recent }))
  await page.route('**/api/places/recent', route => {
    if (route.request().postDataJSON().recent[0]?.levels && ++attempts === 1) return json(route, {}, 503)
    return route.fulfill({ status: 204 })
  })
  await page.goto(mapUrl(POINT) + `&d=${at.lat},${at.lng}&m=lden`)
  await expect.poll(() => popupRequests(page)).toEqual([at])
  await expect(page.getByTestId('open-place').getByTestId('place-title')).toHaveValue('Road microphone')
  const refreshed = page.waitForResponse(response => response.url().endsWith('/api/me'))
  await sendPopupLine(page, popupUpdate(1, false, at.lat, at.lng, 59))
  await refreshed
  await page.getByRole('combobox').tap()
  const row = page.getByRole('option', { name: /Road microphone/ })
  await expect(row).toBeVisible()
  await expect(row).not.toContainText('59.0 dB')
  await expect(page.getByRole('alert')).toHaveText(/Not saved/)
  expect(attempts).toBe(1)
})

test('a signed-out visitor finds the sign-in at the top right and under the places opened, and asks for a link', async ({ page }) => {
  await installHermeticMap(page, POINT)
  await page.route('**/api/me', route => json(route, { error: 'Not signed in' }, 401))
  const asked: unknown[] = []
  await page.route('**/api/auth/email', route => {
    asked.push(route.request().postDataJSON())
    return route.fulfill({ status: 204 })
  })
  await openPoint(page)
  const account = page.getByTestId('account')
  await expect(account.getByRole('button', { name: 'Sign in' })).toBeVisible()
  await expect(account.getByRole('textbox', { name: 'E-mail' })).toHaveCount(0)
  await page.getByRole('combobox').tap()
  await page.getByRole('button', { name: 'Sign in to keep these places on all your devices' }).tap()
  await account.getByRole('textbox', { name: 'E-mail' }).fill(ACCOUNT)
  await account.getByRole('button', { name: 'Send me a link' }).tap()
  await expect(account.getByTestId('sign-in-sent')).toContainText(ACCOUNT)
  expect(asked).toEqual([{ email: ACCOUNT }])
  // Closing the place closes the account's panel; the account at the field's end opens it again.
  await swipeDown(page.getByTestId('mobile-detail-sheet').getByRole('button', { name: /^(Collapse|Expand)$/ }))
  await expect(page.getByTestId('mobile-detail-sheet')).toHaveCount(0)
  await expect(account.getByTestId('sign-in-sent')).toHaveCount(0)
  await account.getByRole('button', { name: 'Sign in' }).tap()
  await expect(account.getByRole('textbox', { name: 'E-mail' })).toBeVisible()
})

test("the mail's code typed where the link was asked signs that page in, claims its takes and offers its places", async ({ page }) => {
  await installHermeticMap(page, POINT)
  await seedBrowserPlaces(page, [{ lat: 50, lng: 14, title: 'Cabin', updatedAt: 3 }])
  await page.addInitScript(() => localStorage.setItem('quietmap.took-without-account', '1'))
  let signedIn = false
  await page.route('**/api/me', route => (signedIn ? json(route, { email: ACCOUNT, titles: [], recent: [] }) : json(route, { error: 'Not signed in' }, 401)))
  await page.route('**/api/auth/email', route => route.fulfill({ status: 204 }))
  const typed: unknown[] = []
  await page.route('**/api/auth/code', route => {
    typed.push(route.request().postDataJSON())
    if (route.request().postDataJSON().code !== '482915') return json(route, { error: 'Wrong or expired code.' }, 404)
    signedIn = true
    return route.fulfill({ status: 204 })
  })
  const claims: string[] = []
  await page.route('**/api/media/claim', route => {
    claims.push(route.request().headers()['x-quietmap-device'])
    return json(route, { claimed: 0, left: 0 })
  })
  const added: unknown[] = []
  await page.route('**/api/places/import', route => {
    added.push(route.request().postDataJSON())
    return json(route, added.at(-1))
  })

  await page.goto(mapUrl(POINT))
  const account = page.getByTestId('account')
  await account.getByRole('button', { name: 'Sign in' }).tap()
  await account.getByRole('textbox', { name: 'E-mail' }).fill(ACCOUNT)
  await account.getByRole('button', { name: 'Send me a link' }).tap()
  const form = account.locator('form[name="sign-in-code"]')
  const code = form.getByRole('textbox', { name: 'Code' })
  await expect(code).toHaveAttribute('autocomplete', 'one-time-code')
  await expect(code).toHaveAttribute('inputmode', 'numeric')
  // Filled in as the mail shows it, a space between the halves.
  await code.fill('482 916')
  await form.getByRole('button', { name: 'Sign in' }).tap()
  await expect(form.getByRole('alert')).toHaveText('Wrong or expired code.')
  expect(claims).toEqual([])
  await code.fill('482915')
  await form.getByRole('button', { name: 'Sign in' }).tap()
  await expect(account.getByRole('button', { name: `Account: ${ACCOUNT}` })).toBeVisible()
  expect(typed).toEqual([{ email: ACCOUNT, code: '482916' }, { email: ACCOUNT, code: '482915' }])
  await expect.poll(() => claims).toEqual([await page.evaluate(() => localStorage.getItem('quietmap.device'))])
  await expect(account.getByText('This browser keeps 1 named place. Add them to your account?')).toBeVisible()
  await account.getByRole('button', { name: 'Add them' }).tap()
  await expect(account.getByRole('button', { name: 'Sign out' })).toBeVisible()
  expect(added).toEqual([{ anchored: true, titles: [{ lat: 50, lng: 14, title: 'Cabin', updatedAt: 3, anchor: { lat: 50, lng: 14 } }], recent: [] }])
})

test("a signed-in visitor's names come from the account and go to it; signed out, the browser's are back", async ({ page }) => {
  await installHermeticMap(page, POINT)
  await seedBrowserPlaces(page, [{ lat: POINT.lat, lng: POINT.lng, title: 'Browser name' }])
  let signedIn = true
  await page.route('**/api/me', route => (signedIn
    ? json(route, { email: ACCOUNT, titles: [{ lat: POINT.lat, lng: POINT.lng, title: 'Account name', updatedAt: 5 }], recent: [] })
    : json(route, { error: 'Not signed in' }, 401)))
  const sent: { lat: number, lng: number, anchor: { lat: number, lng: number }, title: string, updatedAt: number }[] = []
  await page.route('**/api/places/title', route => {
    const name = route.request().postDataJSON()
    expect(route.request().headers()['x-quietmap-account']).toBe(ACCOUNT)
    sent.push(name)
    return json(route, { titles: [{ lat: POINT.lat, lng: POINT.lng, title: name.title, updatedAt: name.updatedAt }] })
  })
  await page.route('**/api/places/recent', route => route.fulfill({ status: 204 }))
  await page.route('**/api/auth/signout', route => {
    signedIn = false
    return route.fulfill({ status: 204 })
  })

  const row = await openPoint(page)
  await expect(row.getByTestId('place-title')).toHaveValue('Account name')
  await page.getByRole('combobox').tap()
  await expect(page.getByRole('option', { name: /Account name/ })).toBeVisible()
  await expect(page.getByRole('button', { name: 'Sign in to keep these places on all your devices' })).toHaveCount(0)
  await page.keyboard.press('Escape')
  await renameOpenPlace(page, 'Renamed')
  await expect.poll(() => sent.map(name => name.title)).toEqual(['Renamed'])
  expect(sent[0]).toMatchObject({ lat: POINT.lat, lng: POINT.lng, anchor: { lat: POINT.lat, lng: POINT.lng } })
  expect(sent[0].updatedAt).toBeGreaterThan(Date.parse('2026-01-01'))
  expect((await storedTitles(page)).map((name: { title: string }) => name.title)).toEqual(['Browser name'])

  const account = page.getByTestId('account')
  await account.getByRole('button', { name: `Account: ${ACCOUNT}` }).tap()
  await account.getByRole('button', { name: 'Sign out' }).tap()
  await expect(account.getByRole('button', { name: 'Sign in' })).toBeVisible()
  await expect((await openPoint(page)).getByTestId('place-title')).toHaveValue('Browser name')
})

test("the link's page signs in only at a press and adds the browser's places only at the visitor's word", async ({ page }) => {
  await installHermeticMap(page, POINT)
  await seedBrowserPlaces(page,
    [{ lat: 50, lng: 14, title: 'Cabin', updatedAt: 3 }],
    [{ lat: 50, lng: 14, place: 'Bedřichov, Czechia', sone: 0.3, lden: 31 }])
  const used: unknown[] = []
  const added: unknown[] = []
  await page.route('**/api/auth/link', route => json(route, { email: ACCOUNT }))
  await page.route('**/api/auth/link/use', route => {
    used.push(route.request().postDataJSON())
    return route.fulfill({ status: 204 })
  })
  await page.route('**/api/places/import', route => {
    added.push(route.request().postDataJSON())
    return json(route, added.at(-1))
  })
  await page.route('**/api/me', route => json(route, { email: ACCOUNT, titles: [], recent: [] }))

  await page.goto('/signin#a-token')
  await expect(page.getByRole('heading', { name: `Sign in as ${ACCOUNT}?` })).toBeVisible()
  // The token has left the address bar, and nothing is used before the press.
  expect(new URL(page.url()).hash).toBe('')
  expect(used).toEqual([])
  await page.getByRole('button', { name: 'Sign in' }).tap()
  await expect(page.getByText('This browser keeps 1 named place and 1 place you opened.')).toBeVisible()
  expect(used).toEqual([{ token: 'a-token' }])
  await page.getByRole('button', { name: 'Add them' }).tap()
  await page.waitForURL(url => url.pathname === '/')
  expect(added).toEqual([{
    anchored: true,
    titles: [{ lat: 50, lng: 14, title: 'Cabin', updatedAt: 3, anchor: { lat: 50, lng: 14 } }],
    // The older record kept neither the opening time nor the point its levels came from.
    recent: [{ lat: 50, lng: 14, place: 'Bedřichov, Czechia', levels: null, openedAt: 0 }],
  }])
  // Added to the account, they stay in this browser's own store as well, for when it signs out.
  expect(await storedTitles(page)).toEqual([{ lat: 50, lng: 14, title: 'Cabin', updatedAt: 3 }])
})

test('an expired link says so and signs nobody in', async ({ page }) => {
  await page.route('**/api/auth/link', route => json(route, { error: 'This link has expired or was used' }, 404))
  await page.goto('/signin#old-token')
  await expect(page.getByRole('heading', { name: 'This link has expired or was used already.' })).toBeVisible()
})
