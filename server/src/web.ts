// The built frontend, served statically, its markdown pages (About, Guide) and sign-in page, and real
// 404s for everything else. The build is the folder frontend/dist points to as the server starts: a
// deploy that points dist at the next build changes nothing under a running server, which serves its
// build until the restart moves it to the next.
// Unknown paths must remain 404s: returning index.html for scanner paths hides mistakes and makes
// sensitive-looking URLs appear to exist. Browsers get the friendly HTML page, API and scanner
// clients get JSON.
import { readFileSync, realpathSync } from 'node:fs'
import { join } from 'node:path'
import fastifyStatic from '@fastify/static'
import type { FastifyInstance } from 'fastify'
import { NOT_FOUND_PAGE_HTML } from './not-found-page.ts'
import { pageHtmlFile, pageOf, pageUrl } from '../../frontend/src/lib/page-paths.ts'

export async function registerWeb(app: FastifyInstance, frontendDist: string, expectedYear: string): Promise<void> {
  const build = realpathSync(frontendDist)
  const builtYear = JSON.parse(readFileSync(join(build, 'map-year.json'), 'utf8')) as unknown
  if (typeof builtYear !== 'string' || !/^\d{4}$/.test(builtYear) || builtYear !== expectedYear) {
    throw new Error(`frontend bundle ${build} is built for year ${JSON.stringify(builtYear)}, not ${expectedYear}`)
  }
  // The URLs of the markdown pages the build found (frontend/src/about, src/guide): only these open a page.
  const pageUrls = new Set(JSON.parse(readFileSync(join(build, 'pages.json'), 'utf8')) as string[])
  // preCompressed: the frontend build writes sibling .br files, served with
  // zero per-request compression CPU.
  // What the build puts under assets/ carries its content's hash in its name, so a browser keeps it and
  // asks no more: asked again at each use, the recorder's worklet waited 12 s on a weak signal before a
  // take began (the owner's takes of 2026-12-16), and each page load asked for every file again.
  // A file sent in its compressed form says the answer depends on what the browser accepts: a cache
  // between would else hand the compressed one, kept for a year, to a client that cannot read it.
  const setHeaders = (response: { setHeader(name: string, value: string): unknown }) => { response.setHeader('Vary', 'Accept-Encoding') }
  await app.register(fastifyStatic, { root: join(build, 'assets'), prefix: '/assets/', preCompressed: true, immutable: true, maxAge: '1y', decorateReply: false, setHeaders })
  await app.register(fastifyStatic, { root: build, preCompressed: true, setHeaders })

  app.setNotFoundHandler(async (request, reply) => {
    // Match the published article paths with their original percent-encoding.
    let pathname: string
    try {
      pathname = new URL(request.raw.url ?? '/', 'http://localhost').pathname
    } catch {
      return reply.status(404).send({ error: 'Not found' })
    }
    const reading = request.method === 'GET' || request.method === 'HEAD'
    const page = pageOf(pathname)
    if (reading && page !== null && pageUrls.has(pageUrl(page))) {
      return reply.sendFile(pageHtmlFile(page))
    }
    // The page that signs in at a press (frontend/src/components/SignInPage.tsx) is never shown in
    // another site's frame, where the press could be stolen.
    if (reading && pathname === '/signin') {
      return reply.header('X-Frame-Options', 'DENY').header('Content-Security-Policy', "frame-ancestors 'none'").sendFile('index.html')
    }
    const wantsHtml =
      reading &&
      !pathname.startsWith('/api/') &&
      (request.headers.accept ?? '').includes('text/html')
    if (wantsHtml) {
      return reply.status(404).type('text/html; charset=utf-8').send(NOT_FOUND_PAGE_HTML)
    }
    return reply.status(404).send({ error: 'Not found' })
  })
}
