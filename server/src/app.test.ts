// The app's own answers: what a failure tells the visitor.
import assert from 'node:assert/strict'
import { chmodSync, readdirSync, writeFileSync } from 'node:fs'
import { mkdtemp, rm } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import test from 'node:test'
import { AccountStore } from './accounts/store.ts'
import { buildApp } from './app.ts'
import { testAppConfig } from './test-fixtures/app-config.ts'
import { ORIGIN, about, id, wav } from './test-fixtures/media-routes.ts'

test('a server error is answered without its message or code: no path or internal state reaches the visitor', async (t) => {
  const app = await buildApp(testAppConfig())
  t.after(() => app.close())
  app.get('/test/fails', async () => {
    throw new Error("EACCES: permission denied, open '/srv/private/accounts.sqlite-uploads/0123'")
  })
  app.get('/test/refuses', async () => {
    throw Object.assign(new Error('the query names no year'), { statusCode: 400 })
  })
  const failed = await app.inject('/test/fails')
  assert.equal(failed.statusCode, 500)
  assert.deepEqual(failed.json(), { statusCode: 500, error: 'Internal Server Error', message: '' })
  // A client's error keeps its words: they are about the request.
  const refused = await app.inject('/test/refuses')
  assert.equal(refused.statusCode, 400)
  assert.equal(refused.json().message, 'the query names no year')
})

test('a server error that names its status as `status` alone, with a Retry-After, is answered with both', async (t) => {
  const app = await buildApp(testAppConfig())
  t.after(() => app.close())
  app.get('/test/later', async () => {
    throw Object.assign(new Error('busy'), { status: 503, headers: { 'retry-after': '5' } })
  })
  const later = await app.inject('/test/later')
  assert.deepEqual([later.statusCode, later.headers['retry-after'], later.json()],
    [503, '5', { statusCode: 503, error: 'Service Unavailable', message: '' }])
})

test("a client's error sets its own headers once", async (t) => {
  const app = await buildApp(testAppConfig())
  t.after(() => app.close())
  app.get('/test/forget', async () => {
    throw Object.assign(new Error('signed out'), { statusCode: 401, headers: { 'set-cookie': 'a=; Max-Age=0' } })
  })
  assert.equal((await app.inject('/test/forget')).headers['set-cookie'], 'a=; Max-Age=0')
})

test('a thrown null is a server error like any other', async (t) => {
  const app = await buildApp(testAppConfig())
  t.after(() => app.close())
  app.get('/test/null', async () => {
    throw null
  })
  const answer = await app.inject('/test/null')
  assert.deepEqual([answer.statusCode, answer.json()], [500, { statusCode: 500, error: 'Internal Server Error', message: '' }])
})

test('a recording whose file fails before its first byte is answered 500, on a host marked noindex too', async (t) => {
  const directory = await mkdtemp(join(tmpdir(), 'qm-app-'))
  t.after(() => rm(directory, { recursive: true, force: true }))
  const database = join(directory, 'accounts.sqlite')
  writeFileSync(join(directory, 'mail-key'), 'never used')
  const app = await buildApp(testAppConfig({ noIndex: true, accounts: { database, origin: ORIGIN, mailKeyFile: join(directory, 'mail-key'), mailFrom: 'Test <test@map.test>' } }))
  t.after(() => app.close())
  const store = new AccountStore(database)
  const email = 'owner@example.org'
  const session = store.useLink(store.requestLink(email, Date.now())!.token, Date.now())
  store.close()
  const signedIn = { origin: ORIGIN, cookie: `__Host-qm_session=${session}`, 'x-quietmap-account': email }
  const kept = await app.inject({ method: 'PUT', url: `/api/media/${id(1)}`, payload: wav(1), headers: { ...signedIn, 'content-type': 'audio/wav', 'x-quietmap-media': about() } })
  assert.equal(kept.statusCode, 200)
  // The file is found and measured, and cannot be opened: its stream fails before its first byte.
  const file = readdirSync(`${database}-media`, { recursive: true, withFileTypes: true }).find(entry => entry.isFile())!
  chmodSync(join(file.parentPath, file.name), 0)
  const unhandled: unknown[] = []
  const keep = (reason: unknown) => unhandled.push(reason)
  process.on('unhandledRejection', keep)
  t.after(() => process.off('unhandledRejection', keep))
  const answer = await Promise.race([app.inject({ url: `/api/media/${id(1)}`, headers: signedIn }), new Promise<null>(resolve => setTimeout(resolve, 3000, null))])
  assert.deepEqual([answer?.statusCode, answer?.headers['x-robots-tag'], answer?.json(), unhandled],
    [500, 'noindex, nofollow, noarchive', { statusCode: 500, error: 'Internal Server Error', message: '' }, []])
})
