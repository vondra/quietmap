// What fails in visitors' browsers, through the whole app: a report is one line of the server's log with
// its message, stack and page, the browser's user agent and the time, and nothing else of the request;
// a body that is not JSON, larger than its bound, or with a field that is not text within its bound is
// refused and leaves no line; a client sends ten reports an hour, all clients a thousand a day.
import assert from 'node:assert/strict'
import { tmpdir } from 'node:os'
import test from 'node:test'
import { ERROR_REPORT_FIELD_MAX, ERROR_REPORT_URL } from '../../../frontend/src/lib/error-report.ts'
import { buildApp, type AppConfig } from '../app.ts'
import { ERROR_REPORT_BYTES_MAX, ERROR_REPORTS_A_DAY } from './error-report.ts'

const CONFIG: AppConfig = {
  popupBin: '/nonexistent/qm-popup',
  rasterBin: '/nonexistent/qm-raster',
  preparedDir: '/nonexistent',
  years: ['2026'],
  popupConcurrency: 1,
  tilesDir: tmpdir(),
  basemapDir: null,
  noIndex: false,
  photonUrl: 'http://127.0.0.1:9',
  valhallaUrl: 'http://127.0.0.1:9',
  stay22: null,
  accounts: null,
}
const IPHONE = 'Mozilla/5.0 (iPhone; CPU iPhone OS 18_7 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.7 Mobile/15E148 Safari/604.1'
const REPORT = {
  message: 'TypeError: Importing a module script failed.',
  stack: 'Lazy\nSuspense\nNoiseDetailContent',
  page: '/',
}

/** The app with the lines of its log that are reports, and a report sent as JSON (`body` as it is when
 *  text) from `client`, an address the rate limit counts. */
async function server(t: test.TestContext) {
  const lines: Record<string, unknown>[] = []
  const app = await buildApp(CONFIG, { logger: { stream: { write: (line: string) => void lines.push(JSON.parse(line)) } } })
  t.after(() => app.close())
  const report = (body: unknown, { client = '203.0.113.40', headers = {} }: { client?: string, headers?: Record<string, string> } = {}) =>
    app.inject({
      method: 'POST', url: ERROR_REPORT_URL, remoteAddress: client,
      payload: typeof body === 'string' ? body : JSON.stringify(body),
      headers: { 'content-type': 'application/json', 'user-agent': IPHONE, ...headers },
    })
  const reported = () => lines.filter(line => line.msg === 'browser error')
  return { report, reported }
}

test('a report is one line of the log with its message, stack, page, user agent and time, and nothing else', async (t) => {
  const { report, reported } = await server(t)
  const before = Date.now()
  const answer = await report({ ...REPORT, place: { lat: 41.06, lng: -8.65 } }, { headers: { cookie: '__Host-qm_session=secret' } })
  assert.equal(answer.statusCode, 204)
  const [line] = reported()
  assert.equal(reported().length, 1)
  assert.deepEqual(line.browserError, { ...REPORT, userAgent: IPHONE })
  assert.ok((line.time as number) >= before && (line.time as number) <= Date.now())
  // Neither the client's address, its cookie nor a field the report does not have.
  const text = JSON.stringify(line)
  for (const absent of ['203.0.113.40', 'secret', '41.06']) assert.ok(!text.includes(absent), absent)
})

test('a body that is not JSON, too large, or not text within the bounds is refused, and leaves no line', async (t) => {
  const { report, reported } = await server(t)
  // Each from a client of its own: a refused report counts against a client's ten as well.
  let clients = 0
  const status = async (body: unknown, headers?: Record<string, string>) =>
    (await report(body, { client: `203.0.113.${++clients}`, headers })).statusCode
  const long = (field: keyof typeof ERROR_REPORT_FIELD_MAX) => ({ ...REPORT, [field]: 'x'.repeat(ERROR_REPORT_FIELD_MAX[field] + 1) })
  for (const body of [long('message'), long('stack'), long('page'), { ...REPORT, stack: undefined }, { ...REPORT, page: 7 }, [REPORT], null, '{"message":']) {
    assert.equal(await status(body), 400, JSON.stringify(body)?.slice(0, 80))
  }
  // JSON only: text or a form, which another site's page may send without asking, is no report.
  assert.equal(await status(REPORT, { 'content-type': 'text/plain' }), 400)
  assert.equal(await status('message=x', { 'content-type': 'application/x-www-form-urlencoded' }), 415)
  assert.equal(await status({ ...REPORT, padding: 'x'.repeat(ERROR_REPORT_BYTES_MAX) }), 413)
  assert.equal(reported().length, 0)
  // Every field at its bound fits, in characters of three bytes too.
  const atBounds = Object.fromEntries(Object.entries(ERROR_REPORT_FIELD_MAX).map(([field, max]) => [field, '€'.repeat(max)]))
  assert.equal(await status(atBounds), 204)
})

test('a client sends ten reports an hour, and all clients a thousand a day', async (t) => {
  const { report, reported } = await server(t)
  const statuses = []
  for (let k = 0; k < 11; k++) statuses.push((await report(REPORT)).statusCode)
  assert.deepEqual(statuses, [...Array(10).fill(204), 429])
  // Another client has its own ten.
  assert.equal((await report(REPORT, { client: '203.0.113.41' })).statusCode, 204)
  for (let client = 0; reported().length < ERROR_REPORTS_A_DAY; client++) {
    for (let k = 0; k < 10 && reported().length < ERROR_REPORTS_A_DAY; k++) {
      assert.equal((await report(REPORT, { client: `198.51.${Math.floor(client / 200)}.${client % 200}` })).statusCode, 204)
    }
  }
  const refused = await report(REPORT, { client: '192.0.2.1' })
  assert.equal(refused.statusCode, 503)
  assert.ok(Number(refused.headers['retry-after']) > 0)
  assert.equal(reported().length, ERROR_REPORTS_A_DAY)
})
