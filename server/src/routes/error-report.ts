// What fails in visitors' browsers (../../../frontend/src/lib/error-report.ts), written as one line of
// the server's log, which the operators read: the message, stack and page the browser sent, its user
// agent and the time. Nothing else of the request is kept. Ten reports a client an hour, and a thousand
// a day from all clients, keep a page failing in a loop, or a flood, from filling the log.
import type { FastifyInstance } from 'fastify'
import { ERROR_REPORT_FIELD_MAX, ERROR_REPORT_URL, type ErrorReport } from '../../../frontend/src/lib/error-report.ts'

const HOUR_MS = 3_600_000
const DAY_MS = 86_400_000
/** Reports one client may send in an hour (an IPv4 address or an IPv6 /64, as ../rate-limit.ts keys them). */
const REPORTS_A_CLIENT_AN_HOUR = { config: { rateLimit: { max: 10, timeWindow: HOUR_MS } } }
/** Reports written in a day: at most about 10 MB of the log. */
export const ERROR_REPORTS_A_DAY = 1000
/** A report's JSON with every field at its bound, at up to three bytes a character. */
export const ERROR_REPORT_BYTES_MAX = 32 * 1024
const USER_AGENT_MAX = 500

/** The report sent, or null when its body is not one: an object whose fields are text within their bounds. */
function reportOf(body: unknown): ErrorReport | null {
  const { message, stack, page } = (typeof body === 'object' && body !== null ? body : {}) as Record<string, unknown>
  const fits = (value: unknown, max: number): value is string => typeof value === 'string' && value.length <= max
  const { message: messageMax, stack: stackMax, page: pageMax } = ERROR_REPORT_FIELD_MAX
  return fits(message, messageMax) && fits(stack, stackMax) && fits(page, pageMax) ? { message, stack, page } : null
}

export async function errorReportRoutes(app: FastifyInstance) {
  // The reports written this day: [the day's start, how many].
  let written = [0, 0]
  app.post(ERROR_REPORT_URL, { ...REPORTS_A_CLIENT_AN_HOUR, bodyLimit: ERROR_REPORT_BYTES_MAX }, async (request, reply) => {
    const report = reportOf(request.body)
    if (!report) {
      return reply.status(400).send({ error: `A report is {message, stack, page}, text of at most ${Object.values(ERROR_REPORT_FIELD_MAX).join(', ')} characters` })
    }
    const now = Date.now()
    if (now - written[0] >= DAY_MS) written = [now, 0]
    if (written[1] >= ERROR_REPORTS_A_DAY) {
      return reply.status(503).header('Retry-After', Math.ceil((written[0] + DAY_MS - now) / 1000)).send({ error: 'Too many reports today' })
    }
    written[1]++
    const userAgent = String(request.headers['user-agent'] ?? '').slice(0, USER_AGENT_MAX)
    request.log.warn({ browserError: { ...report, userAgent } }, 'browser error')
    return reply.status(204).send()
  })
}
