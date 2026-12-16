// The static frontend and the 404 shapes; the build frontend/dist points to as the server starts is
// the one it serves to its end, whatever a deploy points dist at meanwhile.
import assert from 'node:assert/strict'
import { mkdir, mkdtemp, rename, rm, symlink, writeFile } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import test from 'node:test'
import Fastify from 'fastify'
import { registerWeb } from './web.ts'

test('the map, its files and its markdown pages are served; nothing else pretends to exist', async (t) => {
  const frontend = await mkdtemp(join(tmpdir(), '0db-web-'))
  await writeFile(join(frontend, 'index.html'), '<!doctype html><title>quiet-map-test</title>')
  await writeFile(join(frontend, 'known.js'), 'console.log("known")')
  const pages = ['/about', '/about/data-sources', '/about/data-sources/europe', '/about/data-sources/europe/cz',
    '/about/validation', '/about/news', '/guide', '/guide/quiet-parks']
  await mkdir(join(frontend, 'about/data-sources/europe'), { recursive: true })
  await mkdir(join(frontend, 'guide'), { recursive: true })
  for (const page of pages) {
    const [, collection, ...path] = page.split('/')
    await writeFile(join(frontend, path.length ? `${collection}/${path.join('/')}.html` : `${collection}.html`), `<main>${page}</main>`)
  }
  await writeFile(join(frontend, 'pages.json'), JSON.stringify(pages))
  await writeFile(join(frontend, 'map-year.json'), JSON.stringify('2026'))
  t.after(async () => rm(frontend, { recursive: true, force: true }))

  const app = Fastify()
  await registerWeb(app, frontend, '2026')
  t.after(async () => app.close())

  for (const url of ['/', '/?e2e=1']) {
    const response = await app.inject(url)
    assert.equal(response.statusCode, 200, url)
    assert.match(response.body, /quiet-map-test/)
  }
  for (const page of pages) {
    for (const url of [page, page + '/?open=section']) {
      const response = await app.inject(url)
      assert.equal(response.statusCode, 200, url)
      assert.equal(response.body, `<main>${page}</main>`, url)
    }
  }
  assert.equal((await app.inject('/known.js')).statusCode, 200)
  const signIn = await app.inject('/signin')
  assert.equal(signIn.statusCode, 200)
  assert.match(signIn.body, /quiet-map-test/)
  assert.equal(signIn.headers['x-frame-options'], 'DENY')

  for (const url of [
    '/.env', '/.git/config', '/.ssh/id_rsa', '/aboutness', '/about/data-sources/europe/de', '/about//news', '/about//', '/about/news//', '/about/.env',
    '/%2eenv', '/assets/missing.js', '/api/missing', '/about/%6eews', '/%61bout/news', '/about%2fnews',
    '/guides', '/guide/missing', '/guide//quiet-parks', '/guide/quiet-parks//', '/about/quiet-parks', '/guide/news',
    '/signin/', '/signin/x',
  ]) {
    const response = await app.inject(url)
    assert.equal(response.statusCode, 404, url)
    assert.doesNotMatch(response.body, /quiet-map-test/)
  }
  assert.equal((await app.inject({ method: 'POST', url: '/' })).statusCode, 404)
})

test('404 is friendly HTML for browsers, plain JSON for API and non-HTML clients', async (t) => {
  const frontend = await mkdtemp(join(tmpdir(), '0db-web-'))
  await writeFile(join(frontend, 'index.html'), '<!doctype html><title>quiet-map-test</title>')
  await writeFile(join(frontend, 'pages.json'), '["/about"]')
  await writeFile(join(frontend, 'map-year.json'), JSON.stringify('2026'))
  t.after(async () => rm(frontend, { recursive: true, force: true }))

  const app = Fastify()
  await registerWeb(app, frontend, '2026')
  t.after(async () => app.close())

  const browser = await app.inject({ url: '/no-such-page', headers: { accept: 'text/html' } })
  assert.equal(browser.statusCode, 404)
  assert.match(browser.headers['content-type'] ?? '', /text\/html/)
  assert.match(browser.body, /Too quiet/) // the friendly page's headline
  assert.match(browser.body, /\/favicon\.svg/) // logo referenced, never embedded
  assert.doesNotMatch(browser.body, /quiet-map-test/)

  for (const response of [
    await app.inject({ url: '/api/missing', headers: { accept: 'text/html' } }),
    await app.inject('/no-such-page'), // curl-like: no Accept header
  ]) {
    assert.equal(response.statusCode, 404)
    assert.match(response.headers['content-type'] ?? '', /application\/json/)
    assert.deepEqual(response.json(), { error: 'Not found' })
  }
})

test('registerWeb refuses a frontend built without or for another map year', async (t) => {
  const frontend = await mkdtemp(join(tmpdir(), '0db-web-'))
  await writeFile(join(frontend, 'index.html'), '<!doctype html><title>quiet-map-test</title>')
  await writeFile(join(frontend, 'pages.json'), '["/about"]')
  t.after(async () => rm(frontend, { recursive: true, force: true }))

  await assert.rejects(() => registerWeb(Fastify(), frontend, '2026'))
  await writeFile(join(frontend, 'map-year.json'), JSON.stringify('2024'))
  await assert.rejects(() => registerWeb(Fastify(), frontend, '2026'), /2024.*2026/)
})

test('a server serves the build dist pointed to as it started, whatever a deploy points dist at meanwhile', async (t) => {
  const frontend = await mkdtemp(join(tmpdir(), '0db-web-'))
  t.after(async () => rm(frontend, { recursive: true, force: true }))
  for (const build of ['dist-a', 'dist-b']) {
    await mkdir(join(frontend, build, 'assets'), { recursive: true })
    await writeFile(join(frontend, build, 'index.html'), `<!doctype html><title>${build}</title>`)
    await writeFile(join(frontend, build, 'assets', `${build}.js`), build)
    await writeFile(join(frontend, build, 'assets', `${build}.js.br`), `${build} compressed`)
    await writeFile(join(frontend, build, 'pages.json'), '["/about"]')
    await writeFile(join(frontend, build, 'map-year.json'), JSON.stringify('2026'))
  }
  await symlink('dist-a', join(frontend, 'dist'))
  const app = Fastify()
  await registerWeb(app, join(frontend, 'dist'), '2026')
  t.after(async () => app.close())

  // The deploy's swap: a new link renamed over dist.
  await symlink('dist-b', join(frontend, 'dist.next'))
  await rename(join(frontend, 'dist.next'), join(frontend, 'dist'))
  assert.match((await app.inject('/')).body, /<title>dist-a<\/title>/)
  assert.equal((await app.inject('/assets/dist-a.js')).statusCode, 200)
  assert.equal((await app.inject('/assets/dist-b.js')).statusCode, 404)
  // A file named by its content's hash is kept by the browser; the page that names the files is asked for again.
  assert.equal((await app.inject('/assets/dist-a.js')).headers['cache-control'], 'public, max-age=31536000, immutable')
  assert.equal((await app.inject('/')).headers['cache-control'], 'public, max-age=0')
  // The compressed form goes to a browser that accepts it, the plain one to another, and either answer
  // says that it depends on that.
  const compressed = await app.inject({ url: '/assets/dist-a.js', headers: { 'accept-encoding': 'br' } })
  assert.equal(compressed.headers['content-encoding'], 'br')
  assert.equal(compressed.body, 'dist-a compressed')
  const plain = await app.inject({ url: '/assets/dist-a.js', headers: { 'accept-encoding': 'identity' } })
  assert.equal(plain.headers['content-encoding'], undefined)
  assert.equal(plain.body, 'dist-a')
  for (const answer of [compressed, plain]) assert.equal(answer.headers.vary, 'Accept-Encoding')
})
