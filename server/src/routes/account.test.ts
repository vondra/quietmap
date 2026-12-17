// The sign-in and a signed-in visitor's places against a real SQLite file and a fake mail: a link
// asked only from the map's own pages for a plain address, the same answer for any address, three
// links an address an hour, fifty mails a day and ten requests a client an hour, a mail that failed
// neither working nor counting, the day's mails counted before the mail service answers; a link checked
// without being used, used once within its 15 minutes; its code typed with the challenge of the page that
// asked, once, the link and the code using each other up, a fifth wrong code ending that code alone and
// leaving its link, what is not a code refused before the database, no write lock for a challenge without
// a code, ten codes a client an hour counted only from the map, a code kept under the key beside the
// database through a restart, a database from before the codes, a first start in a directory not yet made; the session's cookie, renewed at most
// daily and ended after 180 days unused; a change refused for
// a page that names another account; names under the 30 m rule and the later time, recent places
// replaced one per place with their times, a database from before the times or from the counts read
// without counts, a longitude from a repeated world wrapped, a browser's places added at the visitor's word;
// addresses and sessions forgotten when they end; everything deleted with the account; what is sent
// checked; a server without accounts that answers 503, and the four values configured all or none.
import assert from 'node:assert/strict'
import { createHash, createHmac } from 'node:crypto'
import { mkdir, mkdtemp, readFile, rm, stat, writeFile } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { DatabaseSync } from 'node:sqlite'
import test from 'node:test'
import Fastify from 'fastify'
import rateLimit from '@fastify/rate-limit'
import { readConfig } from '../config.ts'
import { AccountStore, SESSION_MS, WRONG_CODES_A_CODE } from '../accounts/store.ts'
import { HOUR_MS } from '../time.ts'
import { LINK_MS } from '../../../frontend/src/lib/sign-in-code.ts'
import type { SendLink } from '../accounts/mail.ts'
import { MAILS_A_DAY, accountRoutes } from './account.ts'

const ORIGIN = 'https://map.test'
const DAY_MS = 86_400_000

/** The routes on a fresh database, their mail service failing while `failing()`, answering once `held()`
 *  resolves, and counting the mails it was handed in `service.handed`. */
async function server(t: test.TestContext, { limited = false, failing = () => false, held = async () => {} }:
  { limited?: boolean, failing?: () => boolean, held?: () => Promise<void> } = {}) {
  const directory = await mkdtemp(join(tmpdir(), 'qm-accounts-'))
  const database = join(directory, 'accounts.sqlite')
  const store = new AccountStore(database)
  const mails: { to: string, url: string, code: string }[] = []
  const service = { handed: 0 }
  const sendLink: SendLink = async (to, url, code) => {
    service.handed++
    await held()
    if (failing()) throw new Error('Resend answered 500')
    mails.push({ to, url, code })
  }
  const app = Fastify()
  if (limited) await app.register(rateLimit, { global: false })
  await app.register(accountRoutes, { accounts: { store, origin: ORIGIN, sendLink } })
  t.after(async () => {
    await app.close()
    store.close()
    await rm(directory, { recursive: true, force: true })
  })
  const send = (method: 'GET' | 'POST' | 'PUT' | 'DELETE', url: string, payload?: object, headers: Record<string, string> = {}) =>
    app.inject({ method, url, payload, headers: { origin: ORIGIN, ...headers } })
  /** A link asked for `email` from the map's page: the challenge the page is answered. */
  const ask = async (email: string): Promise<string> => {
    const asked = await send('POST', '/api/auth/email', { email })
    assert.equal(asked.statusCode, 200)
    return asked.json().challenge
  }
  /** A signed-in visitor's headers for `email`: the session's cookie and the account the page names. */
  const signIn = async (email: string) => {
    await ask(email)
    const token = new URL(mails.at(-1)!.url).hash.slice(1)
    const used = await send('POST', '/api/auth/link/use', { token })
    assert.equal(used.statusCode, 204)
    return { cookie: String(used.headers['set-cookie']).split(';')[0], 'x-quietmap-account': email }
  }
  return { mails, service, send, ask, signIn, store, database }
}

test('a link is mailed only for a request from the map, checked without being used, and used once', async (t) => {
  const { mails, send } = await server(t)
  assert.equal((await send('POST', '/api/auth/email', { email: 'a@b.cz' }, { origin: 'https://evil.test' })).statusCode, 403)
  // Not an address, or one with a Cyrillic а that shows as gmail.com.
  for (const email of ['not an address', 'owner@gm\u0430il.com', 'owner\u200b@gmail.com']) {
    assert.equal((await send('POST', '/api/auth/email', { email })).statusCode, 400, email)
  }
  assert.equal(mails.length, 0)

  const asked = await send('POST', '/api/auth/email', { email: ' Ondra@Example.org ' })
  assert.equal(asked.statusCode, 200)
  assert.match(asked.json().challenge, /^[\w-]{43}$/)
  assert.equal(asked.headers['cache-control'], 'no-store')
  const url = new URL(mails[0].url)
  assert.equal(mails[0].to, 'ondra@example.org')
  assert.equal(`${url.origin}${url.pathname}`, `${ORIGIN}/signin`)
  // The token is after `#`: a browser never sends it in a request line.
  const token = url.hash.slice(1)
  assert.equal(token.length, 43)

  // A mail scanner's look, or the page's, uses nothing.
  for (let k = 0; k < 2; k++) assert.deepEqual((await send('POST', '/api/auth/link', { token })).json(), { email: 'ondra@example.org' })
  assert.equal((await send('POST', '/api/auth/link/use', { token }, { origin: 'https://evil.test' })).statusCode, 403)
  const used = await send('POST', '/api/auth/link/use', { token })
  assert.equal(used.statusCode, 204)
  assert.match(String(used.headers['set-cookie']), /^__Host-qm_session=[\w-]{43}; Path=\/; Secure; HttpOnly; SameSite=Lax; Max-Age=15552000$/)
  assert.equal((await send('POST', '/api/auth/link/use', { token })).statusCode, 404)
  assert.equal((await send('POST', '/api/auth/link', { token })).statusCode, 404)

  const cookie = String(used.headers['set-cookie']).split(';')[0]
  const me = await send('GET', '/api/me', undefined, { cookie })
  assert.deepEqual(me.json(), { email: 'ondra@example.org', titles: [], recent: [] })
  assert.equal(me.headers['cache-control'], 'no-store')
  assert.equal((await send('GET', '/api/me')).statusCode, 401)
})

test('a link ends 15 minutes after it is mailed; an address gets three an hour, the server fifty a day', async (t) => {
  t.mock.timers.enable({ apis: ['Date'], now: Date.parse('2026-10-25T12:00:00Z') })
  const { mails, send, ask } = await server(t)
  await send('POST', '/api/auth/email', { email: 'late@example.org' })
  t.mock.timers.tick(LINK_MS)
  assert.equal((await send('POST', '/api/auth/link/use', { token: new URL(mails[0].url).hash.slice(1) })).statusCode, 404)

  // Three links of the hour mailed; the fourth is answered alike, with a challenge for no link, and not sent.
  for (let k = 0; k < 3; k++) await ask('many@example.org')
  assert.equal((await send('POST', '/api/auth/code', { challenge: await ask('many@example.org'), code: '000000' })).statusCode, 404)
  assert.equal(mails.filter(mail => mail.to === 'many@example.org').length, 3)
  t.mock.timers.tick(3_600_000)
  await send('POST', '/api/auth/email', { email: 'many@example.org' })
  assert.equal(mails.filter(mail => mail.to === 'many@example.org').length, 4)

  for (let k = mails.length; k < MAILS_A_DAY; k++) await send('POST', '/api/auth/email', { email: `visitor${k}@example.org` })
  assert.equal(mails.length, MAILS_A_DAY)
  const refused = await send('POST', '/api/auth/email', { email: 'one-more@example.org' })
  assert.equal(refused.statusCode, 503)
  assert.ok(Number(refused.headers['retry-after']) > 0)
  t.mock.timers.tick(DAY_MS)
  await ask('one-more@example.org')
  assert.equal(mails.length, MAILS_A_DAY + 1)
})

test("the day's mails are counted before the mail service answers, and given back when it fails", async (t) => {
  let failing = true
  let hold = Promise.resolve()
  const { mails, service, send } = await server(t, { failing: () => failing, held: () => hold })
  for (let k = 0; k < 3; k++) assert.equal((await send('POST', '/api/auth/email', { email: `failed${k}@example.org` })).statusCode, 502)
  failing = false
  let release!: () => void
  hold = new Promise(resolve => { release = resolve })
  let answered = 0
  const answers = Array.from({ length: MAILS_A_DAY + 1 }, (_, k) => send('POST', '/api/auth/email', { email: `visitor${k}@example.org` })
    .finally(() => answered++))
  // Every request is on its way to the mail service, or answered, before any mail goes.
  while (service.handed - 3 + answered < MAILS_A_DAY + 1) await new Promise(resolve => setImmediate(resolve))
  release()
  const statuses = (await Promise.all(answers)).map(answer => answer.statusCode)
  assert.deepEqual([statuses.filter(status => status === 200).length, statuses.filter(status => status === 503).length], [MAILS_A_DAY, 1])
  assert.equal(mails.length, MAILS_A_DAY)
})

test("a code typed with its page's challenge signs in once, with a link's cookie; the link and its code use each other up", async (t) => {
  const { mails, send, ask } = await server(t)
  const challenge = await ask('owner@example.org')
  const [{ url, code }] = mails
  assert.match(code, /^\d{6}$/)
  assert.equal((await send('POST', '/api/auth/code', { challenge, code }, { origin: 'https://evil.test' })).statusCode, 403)
  const used = await send('POST', '/api/auth/code', { challenge, code })
  assert.equal(used.statusCode, 204)
  assert.equal(used.headers['cache-control'], 'no-store')
  assert.match(String(used.headers['set-cookie']), /^__Host-qm_session=[\w-]{43}; Path=\/; Secure; HttpOnly; SameSite=Lax; Max-Age=15552000$/)
  const cookie = String(used.headers['set-cookie']).split(';')[0]
  assert.equal((await send('GET', '/api/me', undefined, { cookie })).json().email, 'owner@example.org')
  assert.deepEqual((await send('POST', '/api/auth/code', { challenge, code })).json(), { error: 'Wrong or expired code.' })
  assert.equal((await send('POST', '/api/auth/link/use', { token: new URL(url).hash.slice(1) })).statusCode, 404)

  const second = await ask('owner@example.org')
  assert.equal((await send('POST', '/api/auth/link/use', { token: new URL(mails[1].url).hash.slice(1) })).statusCode, 204)
  assert.equal((await send('POST', '/api/auth/code', { challenge: second, code: mails[1].code })).statusCode, 404)
})

test("a code works only with its page's challenge, within its link's 15 minutes", async (t) => {
  t.mock.timers.enable({ apis: ['Date'], now: Date.parse('2026-12-04T12:00:00Z') })
  const { mails, send, ask } = await server(t)
  const first = await ask('owner@example.org')
  assert.equal((await send('POST', '/api/auth/code', { challenge: 'A'.repeat(43), code: mails[0].code })).statusCode, 404)
  assert.equal((await send('POST', '/api/auth/code', { challenge: first, code: mails[0].code })).statusCode, 204)
  const second = await ask('owner@example.org')
  t.mock.timers.tick(LINK_MS)
  assert.equal((await send('POST', '/api/auth/code', { challenge: second, code: mails[1].code })).statusCode, 404)
})

test('a wrong code is a miss of its own link alone, whose fifth ends the code and leaves the link', async (t) => {
  const { mails, send, ask } = await server(t)
  const first = await ask('owner@example.org')
  const second = await ask('owner@example.org')
  const typed = (challenge: string, code: string) => send('POST', '/api/auth/code', { challenge, code })
  const wrong = (code: string) => (code === '000000' ? '000001' : '000000')
  for (let k = 0; k < WRONG_CODES_A_CODE; k++) assert.equal((await typed(first, wrong(mails[0].code))).statusCode, 404)
  assert.equal((await typed(first, mails[0].code)).statusCode, 404)
  assert.equal((await send('POST', '/api/auth/link/use', { token: new URL(mails[0].url).hash.slice(1) })).statusCode, 204)
  // The other link's code missed none of those, and four misses of its own leave it working.
  for (let k = 0; k < WRONG_CODES_A_CODE - 1; k++) assert.equal((await typed(second, wrong(mails[1].code))).statusCode, 404)
  assert.equal((await typed(second, mails[1].code)).statusCode, 204)
})

test('what is not a challenge and six digits is refused before the database, and misses nothing', async (t) => {
  const { mails, send, ask } = await server(t)
  const challenge = await ask('owner@example.org')
  const { code } = mails[0]
  const malformed = [{ challenge, code: `${code.slice(0, 3)} ${code.slice(3)}` }, { challenge, code: Number(`1${code}`) },
    { challenge, code: '\u0661\u0662\u0663\u0664\u0665\u0666' }, { challenge, code: code.slice(1) }, { challenge: [challenge], code },
    { challenge: challenge.slice(1), code }, { code }]
  for (const sent of malformed) assert.equal((await send('POST', '/api/auth/code', sent)).statusCode, 400, JSON.stringify(sent))
  assert.equal((await send('POST', '/api/auth/code', { challenge, code })).statusCode, 204)
})

test('a challenge without a code that works takes no write lock', async (t) => {
  const { store, database } = await server(t)
  const writer = new DatabaseSync(database)
  t.after(() => writer.close())
  writer.exec('BEGIN IMMEDIATE')
  try {
    assert.equal(store.useCode('A'.repeat(43), '123456', Date.now()), null)
  } finally {
    writer.exec('ROLLBACK')
  }
})

test('a client types ten codes an hour', async (t) => {
  const { send } = await server(t, { limited: true })
  const typed = () => send('POST', '/api/auth/code', { challenge: 'A'.repeat(43), code: '000000' })
  for (let k = 0; k < 10; k++) assert.equal((await typed()).statusCode, 404)
  assert.equal((await typed()).statusCode, 429)
})

test("another site's requests, refused, use none of a client's codes or links of the hour", async (t) => {
  const { send } = await server(t, { limited: true })
  const elsewhere = { origin: 'https://evil.test' }
  for (let k = 0; k < 12; k++) {
    assert.equal((await send('POST', '/api/auth/code', { challenge: 'A'.repeat(43), code: '000000' }, elsewhere)).statusCode, 403)
    assert.equal((await send('POST', '/api/auth/email', { email: 'owner@example.org' }, elsewhere)).statusCode, 403)
  }
  assert.equal((await send('POST', '/api/auth/code', { challenge: 'A'.repeat(43), code: '000000' })).statusCode, 404)
  assert.equal((await send('POST', '/api/auth/email', { email: 'owner@example.org' })).statusCode, 200)
})

test('a code is kept as an HMAC with its challenge under the key beside the database, which a restart keeps', async (t) => {
  const { mails, ask, database } = await server(t)
  const challenge = await ask('owner@example.org')
  const [{ code }] = mails
  const key = await readFile(`${database}-code-key`)
  assert.equal(key.length, 32)
  assert.equal((await stat(`${database}-code-key`)).mode & 0o777, 0o600)
  const copy = new DatabaseSync(database, { readOnly: true })
  const row = copy.prepare('SELECT * FROM login_links').get() as Record<string, string>
  copy.close()
  assert.equal(row.code_hmac, createHmac('sha256', key).update(row.challenge_sha256).update(code).digest('hex'))
  const sha256 = createHash('sha256').update(code).digest('hex')
  assert.ok(Object.values(row).every(value => value !== code && value !== sha256), JSON.stringify(row))
  const restarted = new AccountStore(database)
  t.after(() => restarted.close())
  assert.ok(restarted.useCode(challenge, code, Date.now()))
})

test('a database from before the codes keeps its links working, and new links get codes', async (t) => {
  const directory = await mkdtemp(join(tmpdir(), 'qm-accounts-'))
  t.after(() => rm(directory, { recursive: true, force: true }))
  const database = join(directory, 'accounts.sqlite')
  const now = Date.now()
  const old = new DatabaseSync(database)
  old.exec(`CREATE TABLE login_links (token_sha256 TEXT PRIMARY KEY, email TEXT NOT NULL, created_at INTEGER NOT NULL, expires_at INTEGER NOT NULL);
    INSERT INTO login_links VALUES ('${createHash('sha256').update('old-token').digest('hex')}', 'owner@example.org', ${now}, ${now + LINK_MS});`)
  old.close()
  const store = new AccountStore(database)
  t.after(() => store.close())
  assert.ok(store.useLink('old-token', now))
  const link = store.requestLink('owner@example.org', now)!
  assert.ok(store.useCode(link.challenge, link.code, now))
})

test("a first start makes the database's directory, the files beside it with it", async (t) => {
  const directory = await mkdtemp(join(tmpdir(), 'qm-accounts-'))
  t.after(() => rm(directory, { recursive: true, force: true }))
  const store = new AccountStore(join(directory, 'accounts', 'accounts.sqlite'))
  t.after(() => store.close())
  assert.ok(store.requestLink('owner@example.org', Date.now()))
})

test('a session is renewed at most daily, its cookie sent anew, and ends 180 days unused or when signed out', async (t) => {
  t.mock.timers.enable({ apis: ['Date'], now: Date.parse('2026-10-25T12:00:00Z') })
  const { send, signIn } = await server(t)
  const headers = await signIn('owner@example.org')
  assert.equal((await send('GET', '/api/me', undefined, headers)).headers['set-cookie'], undefined)
  t.mock.timers.tick(DAY_MS + 1)
  assert.match(String((await send('GET', '/api/me', undefined, headers)).headers['set-cookie']), /Max-Age=15552000$/)
  t.mock.timers.tick(SESSION_MS - 1)
  assert.equal((await send('GET', '/api/me', undefined, headers)).statusCode, 200)
  t.mock.timers.tick(SESSION_MS)
  assert.equal((await send('GET', '/api/me', undefined, headers)).statusCode, 401)

  const again = await signIn('owner@example.org')
  const out = await send('POST', '/api/auth/signout', {}, again)
  assert.equal(out.statusCode, 204)
  assert.match(String(out.headers['set-cookie']), /^__Host-qm_session=; .*Max-Age=0$/)
  assert.equal((await send('GET', '/api/me', undefined, again)).statusCode, 401)
})

test("an account's names follow the 30 m rule and the later time; its recent places are replaced", async (t) => {
  const { send, signIn } = await server(t)
  const headers = await signIn('owner@example.org')
  const name = (lat: number, title: string | null, updatedAt: number) =>
    send('PUT', '/api/places/title', { lat, lng: 14, title, updatedAt }, headers)
  await name(50, 'Door', 10)
  // 20 m north and later: the same place renamed, kept at the door.
  assert.deepEqual((await name(50.00018, 'Front door', 20)).json(), { titles: [{ lat: 50, lng: 14, anchor: { lat: 50, lng: 14 }, title: 'Front door', updatedAt: 20 }] })
  // Another device's older rename, sent late, changes nothing; a time from the future is the server's now.
  assert.deepEqual((await name(50, 'Old', 15)).json().titles.map((t: { title: string }) => t.title), ['Front door'])
  const future = (await name(50, 'Home', Date.now() + DAY_MS)).json().titles[0]
  assert.ok(future.updatedAt <= Date.now())
  assert.deepEqual((await name(50, null, Date.now())).json(), { titles: [] })

  const recent = [
    { lat: 1, lng: 2, place: 'Tijarafe, Spain', levels: { lat: 1.0001, lng: 2, sone: 0.3, lden: 31 }, openedAt: 20 },
    { lat: 3, lng: 4, place: null, levels: null, openedAt: 10 },
  ]
  assert.equal((await send('PUT', '/api/places/recent', { recent }, headers)).statusCode, 204)
  assert.deepEqual((await send('GET', '/api/me', undefined, headers)).json().recent, recent)
  // A list kept under the order by how often reads in the history's order.
  await send('PUT', '/api/places/recent', { recent: [...recent].reverse() }, headers)
  assert.deepEqual((await send('GET', '/api/me', undefined, headers)).json().recent, recent)
  // A time from the future is the server's now; a count a browser still sends is not kept.
  await send('PUT', '/api/places/recent', { recent: [{ lat: 1, lng: 2, count: 3, openedAt: Date.now() + DAY_MS }] }, headers)
  const [kept] = (await send('GET', '/api/me', undefined, headers)).json().recent
  assert.equal(kept.count, undefined)
  assert.ok(kept.openedAt <= Date.now())
  // Another account sees none of it.
  assert.deepEqual((await send('GET', '/api/me', undefined, await signIn('other@example.org'))).json(), { email: 'other@example.org', titles: [], recent: [] })
})

test("two exact named receivers within 30 m are edited independently from another device", async (t) => {
  const { send, signIn } = await server(t)
  const first = await signIn('receiver@example.org')
  const second = await signIn('receiver@example.org')
  const at = { lat: 50.00505, lng: 21.959486 }, near = { lat: 50.005264, lng: 21.959733 }
  const put = (headers: typeof first, namedAt: typeof at, title: string | null, updatedAt: number) =>
    send('PUT', '/api/places/title', { ...namedAt, anchor: namedAt, title, updatedAt }, headers)
  await put(first, near, 'P25', 1)
  await put(second, at, 'P24', 2)
  assert.deepEqual((await send('GET', '/api/me', undefined, first)).json().titles,
    [{ ...at, anchor: at, title: 'P24', updatedAt: 2 }, { ...near, anchor: near, title: 'P25', updatedAt: 1 }])
  // An older tab also edits the nearest saved receiver when its name stands second in the list.
  await send('PUT', '/api/places/title', { ...near, title: 'P25 revised', updatedAt: 3 }, first)
  assert.deepEqual((await put(second, at, null, 4)).json().titles, [{ ...near, anchor: near, title: 'P25 revised', updatedAt: 3 }])
})

test("a browser's places join the account at the visitor's word: names merged, recent places only into none", async (t) => {
  const { send, signIn } = await server(t)
  const headers = await signIn('owner@example.org')
  await send('PUT', '/api/places/title', { lat: 50, lng: 14, title: 'Home', updatedAt: 5 }, headers)
  const browser = {
    titles: [{ lat: 50.0001, lng: 14, title: 'Flat', updatedAt: 9 }, { lat: 48, lng: 16, title: 'Lake' }],
    recent: [{ lat: 48, lng: 16, place: null, levels: { lat: 48, lng: 16, sone: 1.1, lden: 38 }, openedAt: 7 }],
  }
  const merged = (await send('POST', '/api/places/import', browser, headers)).json()
  assert.deepEqual(merged.titles, [{ lat: 50, lng: 14, anchor: { lat: 50, lng: 14 }, title: 'Flat', updatedAt: 9 },
    { lat: 48, lng: 16, anchor: { lat: 48, lng: 16 }, title: 'Lake', updatedAt: 0 }])
  assert.deepEqual(merged.recent, browser.recent)
  const second = (await send('POST', '/api/places/import', { titles: [], recent: [{ lat: 1, lng: 1 }] }, headers)).json()
  assert.deepEqual(second.recent, browser.recent)
})

test('deleting the account deletes its sessions, its places and its links not yet used, overwritten in the file', async (t) => {
  const { mails, send, signIn, database } = await server(t)
  const headers = await signIn('owner@example.org')
  await send('PUT', '/api/places/title', { lat: 50, lng: 14, title: 'Home', updatedAt: 5 }, headers)
  await send('POST', '/api/auth/email', { email: 'owner@example.org' })
  const pending = new URL(mails.at(-1)!.url).hash.slice(1)
  assert.equal((await send('DELETE', '/api/me', undefined, { ...headers, origin: 'https://evil.test' })).statusCode, 403)
  const deleted = await send('DELETE', '/api/me', undefined, headers)
  assert.equal(deleted.statusCode, 204)
  assert.match(String(deleted.headers['set-cookie']), /Max-Age=0$/)
  assert.equal((await send('GET', '/api/me', undefined, headers)).statusCode, 401)
  assert.equal((await send('POST', '/api/auth/link/use', { token: pending })).statusCode, 404)
  for (const file of [database, `${database}-wal`, `${database}-journal`]) {
    assert.equal((await readFile(file).catch(() => Buffer.alloc(0))).includes('owner@example.org'), false, file)
  }
  assert.deepEqual((await send('GET', '/api/me', undefined, await signIn('owner@example.org'))).json().titles, [])
})

test('a mail that could not be sent neither works nor counts against the address', async (t) => {
  let failing = true
  const { mails, send } = await server(t, { failing: () => failing })
  for (let k = 0; k < 3; k++) assert.equal((await send('POST', '/api/auth/email', { email: 'owner@example.org' })).statusCode, 502)
  failing = false
  for (let k = 0; k < 3; k++) assert.equal((await send('POST', '/api/auth/email', { email: 'owner@example.org' })).statusCode, 200)
  assert.equal(mails.length, 3)
})

test('a client asks for ten links an hour', async (t) => {
  const { send } = await server(t, { limited: true })
  for (let k = 0; k < 10; k++) assert.equal((await send('POST', '/api/auth/email', { email: `v${k}@example.org` })).statusCode, 200)
  assert.equal((await send('POST', '/api/auth/email', { email: 'v10@example.org' })).statusCode, 429)
})

test('a change from a page that names another account is refused, as another tab signed in anew', async (t) => {
  const { send, signIn } = await server(t)
  const first = await signIn('first@example.org')
  const second = await signIn('second@example.org')
  // The first page, still showing its account, with the browser's cookie now the second's.
  const stale = { ...second, 'x-quietmap-account': first['x-quietmap-account'] }
  assert.equal((await send('PUT', '/api/places/title', { lat: 50, lng: 14, title: 'Home', updatedAt: 5 }, stale)).statusCode, 409)
  assert.equal((await send('DELETE', '/api/me', undefined, stale)).statusCode, 409)
  assert.equal((await send('PUT', '/api/places/title', { lat: 50, lng: 14, title: 'Home', updatedAt: 5 })).statusCode, 401)
  assert.deepEqual((await send('GET', '/api/me', undefined, second)).json().titles, [])
})

test('a longitude from a repeated world is wrapped, and the recent places are one a place', async (t) => {
  const { send, signIn } = await server(t)
  const headers = await signIn('owner@example.org')
  const named = (await send('PUT', '/api/places/title', { lat: -16.5, lng: 181, title: 'Taveuni', updatedAt: 5 }, headers)).json()
  assert.deepEqual(named.titles, [{ lat: -16.5, lng: -179, anchor: { lat: -16.5, lng: -179 }, title: 'Taveuni', updatedAt: 5 }])
  const twice = [{ lat: 50, lng: 14, place: 'A' }, { lat: 50.0001, lng: 14, place: 'B' }, { lat: 49, lng: 374 }]
  assert.equal((await send('PUT', '/api/places/recent', { recent: twice }, headers)).statusCode, 204)
  assert.deepEqual((await send('GET', '/api/me', undefined, headers)).json().recent, [
    { lat: 50, lng: 14, place: 'A', levels: null, openedAt: 0 },
    { lat: 49, lng: 14, place: null, levels: null, openedAt: 0 },
  ])
  await send('PUT', '/api/places/recent', { recent: [...twice, twice[0]], anchored: true }, headers)
  assert.deepEqual((await send('GET', '/api/me', undefined, headers)).json().recent.map((row: {lat: number}) => row.lat),
    [50, 50.0001, 49])
})

test('a database from before the recent places had times, half migrated, or from when they were counted, reads them without counts', async (t) => {
  const directory = await mkdtemp(join(tmpdir(), 'qm-accounts-'))
  t.after(() => rm(directory, { recursive: true, force: true }))
  const count = 'count INTEGER NOT NULL DEFAULT 1', opened = 'opened_at INTEGER NOT NULL DEFAULT 0'
  for (const [version, columns] of [[], [count], [count, opened], [opened]].entries()) {
    const database = join(directory, `accounts-${version}.sqlite`)
    const old = new DatabaseSync(database)
    old.exec(`CREATE TABLE users (id INTEGER PRIMARY KEY, email TEXT NOT NULL UNIQUE, created_at INTEGER NOT NULL);
      CREATE TABLE recent_places (user_id INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE,
        position INTEGER NOT NULL, lat REAL NOT NULL, lng REAL NOT NULL, place TEXT, sone REAL, lden REAL,
        PRIMARY KEY (user_id, position));
      CREATE TABLE place_titles (user_id INTEGER NOT NULL, position INTEGER NOT NULL, lat REAL NOT NULL,
        lng REAL NOT NULL, title TEXT NOT NULL, updated_at INTEGER NOT NULL, PRIMARY KEY (user_id, position));
      INSERT INTO users VALUES (1, 'owner@example.org', 0);
      INSERT INTO place_titles VALUES (1, 0, 50.0001, 14, 'House', 4);
      INSERT INTO recent_places VALUES (1, 0, 50, 14, 'Kytín', 0.4, 33);`)
    for (const column of columns) old.exec(`ALTER TABLE recent_places ADD COLUMN ${column}`)
    old.close()
    const store = new AccountStore(database)
    // Rows come with no prototype: compared as plain objects.
    assert.deepEqual(store.places(1).recent, [{ lat: 50, lng: 14, place: 'Kytín', levels: null, openedAt: 0 }])
    store.setRecent(1, [])
    assert.deepEqual(store.places(1).titles, [{ lat: 50.0001, lng: 14, title: 'House', updatedAt: 4, anchor: {lat: 50, lng: 14} }])
    store.close()
    const kept = new DatabaseSync(database)
    assert.deepEqual(kept.prepare('PRAGMA table_info(recent_places)').all().map(column => column.name),
      ['user_id', 'position', 'lat', 'lng', 'place', 'sone', 'lden', 'opened_at', 'level_lat', 'level_lng'])
    kept.close()
  }
})

test('an address that asked for a link is forgotten after the hour, a session once it ends', async (t) => {
  t.mock.timers.enable({ apis: ['Date'], now: Date.parse('2026-10-25T12:00:00Z') })
  const { send, signIn, store, database } = await server(t)
  await signIn('owner@example.org')
  await send('POST', '/api/auth/email', { email: 'never@example.org' })
  const rows = () => {
    const db = new DatabaseSync(database, { readOnly: true })
    const counts = [db.prepare('SELECT count(*) AS n FROM login_links').get(), db.prepare('SELECT count(*) AS n FROM sessions').get()]
    db.close()
    return counts.map(row => (row as { n: number }).n)
  }
  store.forgetEnded(Date.now() + HOUR_MS - 1)
  assert.deepEqual(rows(), [1, 1])
  store.forgetEnded(Date.now() + HOUR_MS)
  assert.deepEqual(rows(), [0, 1])
  store.forgetEnded(Date.now() + SESSION_MS)
  assert.deepEqual(rows(), [0, 0])
})

test('what is sent is checked: coordinates, names, the most places, and a change without the session', async (t) => {
  const { send, signIn } = await server(t)
  const headers = await signIn('owner@example.org')
  for (const sent of [{ lat: 91, lng: 0, title: 'x' }, { lat: 0, lng: 0, title: 'x'.repeat(81) }, { lat: 0, lng: 0, title: '  ' }, { lat: 0, lng: 0, title: 5 }]) {
    assert.equal((await send('PUT', '/api/places/title', sent, headers)).statusCode, 400, JSON.stringify(sent))
  }
  const tooMany = Array.from({ length: 51 }, (_, k) => ({ lat: k, lng: 0 }))
  assert.equal((await send('PUT', '/api/places/recent', { recent: tooMany }, headers)).statusCode, 400)
  assert.equal((await send('PUT', '/api/places/recent', { recent: 'all' }, headers)).statusCode, 400)
  assert.equal((await send('POST', '/api/places/import', { titles: Array(201).fill({ lat: 0, lng: 0, title: 'x' }), recent: [] }, headers)).statusCode, 400)
  assert.equal((await send('PUT', '/api/places/title', { lat: 0, lng: 0, title: 'x' })).statusCode, 401)
})

test('a server without the accounts answers every sign-in route 503', async (t) => {
  const app = Fastify()
  await app.register(accountRoutes, { accounts: null })
  t.after(() => app.close())
  for (const [method, url] of [['POST', '/api/auth/email'], ['POST', '/api/auth/link'], ['GET', '/api/me'], ['PUT', '/api/places/title']] as const) {
    assert.equal((await app.inject({ method, url, payload: {}, headers: { origin: ORIGIN } })).statusCode, 503, url)
  }
})

test('the sign-in is its four values or none, its origin an https origin and its key file readable', async (t) => {
  const prepared = await mkdtemp(join(tmpdir(), 'qm-accounts-config-'))
  t.after(() => rm(prepared, { recursive: true, force: true }))
  await mkdir(join(prepared, '2026'))
  await writeFile(join(prepared, 'key'), 'secret')
  const env = {
    PORT: '8000',
    QM_POPUP_BIN: process.execPath,
    QM_RASTER_BIN: process.execPath,
    QM_PREPARED_DIR: prepared,
    QM_YEARS: '2026',
    QM_TILES_DIR: prepared,
  }
  const accounts = {
    QM_ACCOUNTS_DB: join(prepared, 'accounts.sqlite'),
    QM_PUBLIC_ORIGIN: 'https://quietmap.org',
    QM_MAIL_KEY_FILE: join(prepared, 'key'),
    QM_MAIL_FROM: 'Quiet Map <sign-in@quietmap.org>',
  }
  assert.equal(readConfig(env).accounts, null)
  assert.deepEqual(readConfig({ ...env, ...accounts }).accounts, {
    database: accounts.QM_ACCOUNTS_DB, origin: 'https://quietmap.org', mailKeyFile: accounts.QM_MAIL_KEY_FILE, mailFrom: accounts.QM_MAIL_FROM,
  })
  assert.throws(() => readConfig({ ...env, ...accounts, QM_MAIL_FROM: '' }), /QM_MAIL_FROM is not set/)
  for (const origin of ['https://quietmap.org/', 'http://quietmap.org', 'quietmap.org']) {
    assert.throws(() => readConfig({ ...env, ...accounts, QM_PUBLIC_ORIGIN: origin }), /QM_PUBLIC_ORIGIN/, origin)
  }
  assert.throws(() => readConfig({ ...env, ...accounts, QM_MAIL_KEY_FILE: join(prepared, 'missing') }), /ENOENT/)
})
