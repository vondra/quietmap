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
