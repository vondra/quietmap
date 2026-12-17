// The app's own answers: what a failure tells the visitor.
import assert from 'node:assert/strict'
import test from 'node:test'
import { buildApp } from './app.ts'
import { testAppConfig } from './test-fixtures/app-config.ts'

test('a server error answers its status alone: no message, path or internal state reaches the visitor', async (t) => {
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
  assert.deepEqual(failed.json(), { error: 'Internal Server Error' })
  // A client's error keeps its words: they are about the request.
  const refused = await app.inject('/test/refuses')
  assert.equal(refused.statusCode, 400)
  assert.equal(refused.json().message, 'the query names no year')
})

test('an error that names its status as `status` alone is answered with it, as Fastify does', async (t) => {
  const app = await buildApp(testAppConfig())
  t.after(() => app.close())
  app.get('/test/busy', async () => {
    throw Object.assign(new Error('busy'), { status: 503 })
  })
  app.get('/test/gone', async () => {
    throw Object.assign(new Error('no such thing'), { status: 404 })
  })
  const busy = await app.inject('/test/busy')
  assert.deepEqual([busy.statusCode, busy.json()], [503, { error: 'Service Unavailable' }])
  assert.equal((await app.inject('/test/gone')).statusCode, 404)
})

test("a server error keeps its own headers, a Retry-After among them", async (t) => {
  const app = await buildApp(testAppConfig())
  t.after(() => app.close())
  app.get('/test/later', async () => {
    throw Object.assign(new Error('busy'), { statusCode: 503, headers: { 'retry-after': '5' } })
  })
  const later = await app.inject('/test/later')
  assert.deepEqual([later.statusCode, later.headers['retry-after'], later.json()], [503, '5', { error: 'Service Unavailable' }])
})
