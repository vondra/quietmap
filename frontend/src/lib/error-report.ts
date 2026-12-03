// What fails in a visitor's browser, sent to the map's server to be fixed (its log keeps it,
// server/src/routes/error-report.ts): the error's message and stack, and the page's path, without its
// query or fragment, where an address given or the open place may stand. The request carries no cookie
// and no referrer; the browser adds its user agent, the server the time. A page sends each error once
// and at most ERROR_REPORTS_A_PAGE of them: an error repeated in a loop sends one report.

export const ERROR_REPORT_URL = '/api/error-report'
/** The longest message, stack and page path a report carries (characters): about 100 frames of stack. */
export const ERROR_REPORT_FIELD_MAX = { message: 1_000, stack: 8_000, page: 1_000 }
const ERROR_REPORTS_A_PAGE = 10

export interface ErrorReport {
  message: string
  stack: string
  page: string
}

/** The report of `error`, thrown or rejected, with the components it was drawn in (React's component
 *  stack) after its own stack, each field cut to its bound. */
export function errorReportOf(error: unknown, componentStack = ''): ErrorReport {
  const message = error instanceof Error ? `${error.name}: ${error.message}` : String(error)
  const stack = [error instanceof Error ? error.stack : '', componentStack].filter(Boolean).join('\n')
  return {
    message: message.slice(0, ERROR_REPORT_FIELD_MAX.message),
    stack: stack.slice(0, ERROR_REPORT_FIELD_MAX.stack),
    page: location.pathname.slice(0, ERROR_REPORT_FIELD_MAX.page),
  }
}

const reported = new Set<string>()

/** Sends the report of `error` unless this page sent one of the same message; a report that does not
 *  arrive is lost. */
export function sendErrorReport(error: unknown, componentStack?: string) {
  const report = errorReportOf(error, componentStack)
  if (reported.has(report.message) || reported.size >= ERROR_REPORTS_A_PAGE) return
  reported.add(report.message)
  // keepalive: a reload pressed at once does not cancel it.
  void fetch(ERROR_REPORT_URL, {
    method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify(report), keepalive: true,
    credentials: 'omit', referrerPolicy: 'no-referrer',
  }).catch(() => {})
}

/** Reports what fails outside the page's components: an error thrown, a promise rejected and never
 *  caught. An error event without an error (another origin's script, Chrome's ResizeObserver note)
 *  carries nothing to fix. */
export function reportErrorsOutsideReact() {
  window.addEventListener('error', event => {
    if (event.error != null) sendErrorReport(event.error)
  })
  window.addEventListener('unhandledrejection', event => sendErrorReport(event.reason))
}
