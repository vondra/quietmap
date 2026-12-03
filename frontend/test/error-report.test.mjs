// What fails in a visitor's browser, as the page reports it: the message, the stack with React's
// components after it and the page's path without its query or fragment (an address given, the open
// place), each cut to its bound; one report a message and ten a page, sent without cookies or referrer so
// that a reload does not cancel it, and lost quietly when it does not arrive; what is thrown or rejected outside React reported too, an error event
// without an error (Chrome's ResizeObserver note) not.
import assert from 'node:assert/strict'
import test from 'node:test'

let pages = 0
/** The reporter as a newly opened page has it, at `pathname` and `search` with the open place in the
 *  fragment, with the reports it sent and the listeners it added to the window. */
async function openPage(t, { pathname = '/', search = '' } = {}) {
  const sent = []
  const listeners = {}
  const fetchBefore = globalThis.fetch
  globalThis.location = { pathname, search, hash: '#lat=41.06&lng=-8.65&d=41.06322,-8.64882' }
  globalThis.window = { addEventListener: (type, listener) => { listeners[type] = listener } }
  globalThis.fetch = async (url, init) => {
    sent.push({ url, init, report: JSON.parse(init.body) })
    return new Response(null, { status: 204 })
  }
  t.after(() => {
    delete globalThis.location
    delete globalThis.window
    globalThis.fetch = fetchBefore
  })
  return { ...await import(`../src/lib/error-report.ts?page=${++pages}`), sent, listeners }
}

test('a report carries the message, the stack with the components after it, and the page\'s path alone', async (t) => {
  const { errorReportOf, ERROR_REPORT_FIELD_MAX } = await openPage(t, { pathname: '/signin', search: '?email=someone@example.org' })
  const error = new TypeError('Importing a module script failed.')
  const report = errorReportOf(error, '\n    at Lazy\n    at Suspense')
  assert.equal(report.message, 'TypeError: Importing a module script failed.')
  assert.ok(report.stack.startsWith(error.stack))
  assert.ok(report.stack.endsWith('\n    at Lazy\n    at Suspense'))
  assert.equal(report.page, '/signin')
  // A rejection with something that is no error.
  assert.deepEqual(errorReportOf('Load failed'), { message: 'Load failed', stack: '', page: '/signin' })
  const long = new Error('m'.repeat(5_000))
  long.stack = 's'.repeat(20_000)
  const cut = errorReportOf(long, 'c'.repeat(9_000))
  assert.equal(cut.message.length, ERROR_REPORT_FIELD_MAX.message)
  assert.equal(cut.stack.length, ERROR_REPORT_FIELD_MAX.stack)
})

test('a page sends each message once and at most ten reports, as JSON without cookies or referrer that a reload does not cancel', async (t) => {
  const { sendErrorReport, ERROR_REPORT_URL, sent } = await openPage(t)
  sendErrorReport(new Error('the same'), '\n    at Popup')
  sendErrorReport(new Error('the same'))
  assert.equal(sent.length, 1)
  const [{ url, init, report }] = sent
  assert.equal(url, ERROR_REPORT_URL)
  assert.deepEqual([init.method, init.headers['Content-Type'], init.keepalive], ['POST', 'application/json', true])
  assert.deepEqual([init.credentials, init.referrerPolicy], ['omit', 'no-referrer'])
  assert.equal(report.message, 'Error: the same')
  assert.ok(report.stack.endsWith('\n    at Popup'))
  for (let k = 0; k < 20; k++) sendErrorReport(new Error(`in a loop ${k}`))
  assert.equal(sent.length, 10)
})

test('a report that does not arrive is lost without a rejection of its own', async (t) => {
  const { sendErrorReport } = await openPage(t)
  let asked = 0
  globalThis.fetch = () => { asked++; return Promise.reject(new TypeError('Load failed')) }
  sendErrorReport(new Error('offline'))
  // An unhandled rejection would fail this test once the event loop turns.
  await new Promise(resolve => setTimeout(resolve, 10))
  assert.equal(asked, 1)
})

test('what is thrown or rejected outside React is reported; an error event without an error is not', async (t) => {
  const { reportErrorsOutsideReact, sent, listeners } = await openPage(t)
  reportErrorsOutsideReact()
  listeners.error({ error: new RangeError('Invalid time value'), message: 'Uncaught RangeError: Invalid time value' })
  listeners.error({ error: null, message: 'ResizeObserver loop completed with undelivered notifications.' })
  listeners.unhandledrejection({ reason: new TypeError('Load failed') })
  assert.deepEqual(sent.map(each => each.report.message), ['RangeError: Invalid time value', 'TypeError: Load failed'])
})
