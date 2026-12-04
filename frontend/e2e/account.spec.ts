// The optional sign-in in a real browser, the server mocked: a signed-out visitor finds it at the top
// right and under the history of places opened, and asks for a link; the mail's code typed there, with
// the challenge the page was answered, signs that page in, as a phone's app added to the Home Screen
// needs, the takes it sent without an account then claimed and its places left in it, a session the
// map cannot read at once read again at a press, the code awaited kept through a reload until its time,
// Change or a sign-in by any way, the digits leaving with it; the link's page signs in only at a press and
// adds the browser's places only at the visitor's word, keeping them in the browser too; a signed-in
// visitor's names come from the account and go to it, the browser's own left as they were until
// signing out at the top right.
import { expect, test, type Page, type Route } from '@playwright/test'
import { popupUpdate } from './answers'
import { PHONE, POINT, installHermeticMap, mapUrl, openPoint, popupRequests, renameOpenPlace, sendPopupLine, swipeDown } from './support'

test.use(PHONE)

const ACCOUNT = 'owner@example.org'
/** The challenge the map answers a page that asks for a link. */
const CHALLENGE = 'c'.repeat(43)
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
    return json(route, { challenge: CHALLENGE })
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
  // Closing the place closes the account's panel; the account at the field's end opens it again, on the
  // code awaited.
  await swipeDown(page.getByTestId('mobile-detail-sheet').getByRole('button', { name: /^(Collapse|Expand)$/ }))
  await expect(page.getByTestId('mobile-detail-sheet')).toHaveCount(0)
  await expect(account.getByTestId('sign-in-sent')).toHaveCount(0)
  await account.getByRole('button', { name: 'Sign in' }).tap()
  await expect(account.getByTestId('sign-in-sent')).toContainText(ACCOUNT)
})

/** A signed-out map whose server mails a code, takes 482915 with the page's challenge once `answer`
 *  resolves, answers the session as `me` does once signed in, and signs out, asked for a link at the top
 *  right; the codes typed and the claims made are kept, and `signIn` signs in as a link elsewhere would. */
async function codeMap(page: Page, { me = route => json(route, { email: ACCOUNT, titles: [], recent: [] }), answer = Promise.resolve() }:
  { me?: (route: Route) => Promise<void>, answer?: Promise<void> } = {}) {
  await installHermeticMap(page, POINT)
  let signedIn = false
  await page.route('**/api/me', route => (signedIn ? me(route) : json(route, { error: 'Not signed in' }, 401)))
  await page.route('**/api/auth/signout', route => {
    signedIn = false
    return route.fulfill({ status: 204 })
  })
  await page.route('**/api/auth/email', route => json(route, { challenge: CHALLENGE }))
  const typed: unknown[] = []
  await page.route('**/api/auth/code', async route => {
    typed.push(route.request().postDataJSON())
    await answer
    if (route.request().postDataJSON().code !== '482915') return json(route, { error: 'Wrong or expired code.' }, 404)
    signedIn = true
    return route.fulfill({ status: 204 })
  })
  const claims: string[] = []
  await page.route('**/api/media/claim', route => {
    claims.push(route.request().headers()['x-quietmap-device'])
    return json(route, { claimed: 0, left: 0 })
  })
  await page.goto(mapUrl(POINT))
  const account = page.getByTestId('account')
  await account.getByRole('button', { name: 'Sign in' }).tap()
  await account.getByRole('textbox', { name: 'E-mail' }).fill(ACCOUNT)
  await account.getByRole('button', { name: 'Send me a link' }).tap()
  const form = account.locator('form[name="sign-in-code"]')
  return { account, form, code: form.getByRole('textbox', { name: 'Code' }), typed, claims, signIn: () => { signedIn = true } }
}

test("the mail's code typed where the link was asked signs that page in, claims its takes and leaves its places", async ({ page }) => {
  await seedBrowserPlaces(page, [{ lat: 50, lng: 14, title: 'Cabin', updatedAt: 3 }])
  await page.addInitScript(() => localStorage.setItem('quietmap.took-without-account', '1'))
  const imported: unknown[] = []
  await page.route('**/api/places/import', route => {
    imported.push(route.request().postDataJSON())
    return json(route, {}, 500)
  })
  const { account, form, code, typed, claims } = await codeMap(page)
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
  await expect(account.getByRole('button', { name: 'Sign out' })).toBeVisible()
  expect(typed).toEqual([{ challenge: CHALLENGE, code: '482916' }, { challenge: CHALLENGE, code: '482915' }])
  await expect.poll(() => claims).toEqual([await page.evaluate(() => localStorage.getItem('quietmap.device'))])
  // The browser's own places stay in it, offered to no account.
  expect(imported).toEqual([])
  expect((await storedTitles(page)).map((title: { title: string }) => title.title)).toEqual(['Cabin'])
})

test('a session the map cannot read once the code signed in is read again at a press, the code gone', async ({ page }) => {
  let reachable = false
  const { account, form, code } = await codeMap(page, { me: route => (reachable
    ? json(route, { email: ACCOUNT, titles: [], recent: [] })
    : route.abort('connectionfailed')) })
  await code.fill('482915')
  await form.getByRole('button', { name: 'Sign in' }).tap()
  await expect(account.getByRole('alert')).toHaveText('The sign-in could not be confirmed.')
  await expect(account.getByRole('textbox')).toHaveCount(0)
  reachable = true
  await account.getByRole('button', { name: 'Try again' }).tap()
  await expect(account.getByRole('button', { name: `Account: ${ACCOUNT}` })).toBeVisible()
})

const awaitedCode = (page: Page) => page.evaluate(() => localStorage.getItem('quietmap.sign-in-code'))

test("a code asked for before the page loaded anew, as a phone's app reloaded while its visitor read the mail, still signs in", async ({ page }) => {
  const { account, typed } = await codeMap(page)
  await expect(account.getByTestId('sign-in-sent')).toContainText(ACCOUNT)
  // The app opened again from its icon: a new page, its panel closed.
  await page.goto('about:blank')
  await page.goto(mapUrl(POINT))
  await expect(account.getByTestId('sign-in-sent')).toContainText(ACCOUNT)
  await page.screenshot({ path: test.info().outputPath('code-after-reload.png') })
  const form = account.locator('form[name="sign-in-code"]')
  await form.getByRole('textbox', { name: 'Code' }).fill('482915')
  await form.getByRole('button', { name: 'Sign in' }).tap()
  await expect(account.getByRole('button', { name: `Account: ${ACCOUNT}` })).toBeVisible()
  expect(typed).toEqual([{ challenge: CHALLENGE, code: '482915' }])
  expect(await awaitedCode(page)).toBeNull()
})

test('the code step stays through wrong codes until its time ends, then gives the address back, its digits gone', async ({ page }) => {
  const { account, form, code, typed } = await codeMap(page)
  await expect(account.getByTestId('sign-in-sent')).toContainText(ACCOUNT)
  // The code ends four seconds from now, as one asked for nearly fifteen minutes ago; the panel opens on it anew.
  await page.evaluate(() => {
    const awaited = JSON.parse(localStorage.getItem('quietmap.sign-in-code')!)
    localStorage.setItem('quietmap.sign-in-code', JSON.stringify({ ...awaited, until: Date.now() + 4000 }))
  })
  await page.keyboard.press('Escape')
  await account.getByRole('button', { name: 'Sign in' }).tap()
  // Six wrong codes, one past the server's five: the field stays, as only its time ends it here.
  for (let k = 1; k <= 6; k++) {
    await code.fill('111111')
    await form.getByRole('button', { name: 'Sign in' }).tap()
    await expect.poll(() => typed.length).toBe(k)
  }
  await expect(account.getByRole('alert')).toHaveText('The code has expired.')
  await expect(account.getByRole('textbox', { name: 'E-mail' })).toHaveValue(ACCOUNT)
  expect(await awaitedCode(page)).toBeNull()
  await account.getByRole('button', { name: 'Send me a link' }).tap()
  await expect(code).toHaveValue('')
})

test("Change waits while a code is checked, leaves another tab's newer code, and takes the digits with it", async ({ page }) => {
  let answer!: () => void
  const { account, form, code } = await codeMap(page, { answer: new Promise(resolve => { answer = resolve }) })
  await code.fill('111111')
  await form.getByRole('button', { name: 'Sign in' }).tap()
  await expect(form.getByRole('button', { name: 'Change' })).toBeDisabled()
  answer()
  await expect(form.getByRole('alert')).toHaveText('Wrong or expired code.')
  const newer = { challenge: 'd'.repeat(43), address: ACCOUNT, until: Date.now() + 60_000 }
  await page.evaluate(newer => localStorage.setItem('quietmap.sign-in-code', JSON.stringify(newer)), newer)
  await form.getByRole('button', { name: 'Change' }).tap()
  await expect(account.getByRole('textbox', { name: 'E-mail' })).toHaveValue(ACCOUNT)
  expect(JSON.parse(await awaitedCode(page) ?? 'null')).toEqual(newer)
  await account.getByRole('button', { name: 'Send me a link' }).tap()
  await expect(code).toHaveValue('')
})

test('a sign-in by the link elsewhere forgets the code awaited, so a later sign-out opens no dead code step', async ({ page }) => {
  const { account, signIn } = await codeMap(page)
  await expect(account.getByTestId('sign-in-sent')).toContainText(ACCOUNT)
  signIn()
  await page.evaluate(() => window.dispatchEvent(new Event('focus')))
  await expect(account.getByRole('button', { name: 'Sign out' })).toBeVisible()
  expect(await awaitedCode(page)).toBeNull()
  await account.getByRole('button', { name: 'Sign out' }).tap()
  await expect(account.getByRole('textbox', { name: 'E-mail' })).toBeVisible()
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
