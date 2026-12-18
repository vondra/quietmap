// A markdown page is found by its collection and path, a page that cannot be published stops the
// build, every link to a section lands on a heading of its page (the pages' own links, their "On this
// page" lists, the popup's weather link), and a guide carries its dates, canonical address, Article
// markup and captioned pictures from its own files alone, and llms.txt lists every page in its index's order.
import assert from 'node:assert/strict'
import { globSync, readFileSync } from 'node:fs'
import { join } from 'node:path'
import test, { after, before } from 'node:test'
import { createElement } from 'react'
import { renderToStaticMarkup } from 'react-dom/server'
import Markdown from 'react-markdown'
import remarkGfm from 'remark-gfm'
import { createServer } from 'vite'

import { expandYearSources, readYears } from '../scripts/year-sources.ts'
import { splitFrontMatter } from '../src/lib/page-front-matter.ts'
import { ABOUT_WEATHER, COLLECTIONS, dataSourcesYearScope, pageFiles, pageHtmlFile, pageOf, pagePathOfFile, pageUrl } from '../src/lib/page-paths.ts'
import { PAGE_REHYPE_PLUGINS, sectionId } from '../src/lib/page-sections.ts'

const FRONTEND = new URL('..', import.meta.url).pathname

/** Every page's HTML as the page renders its markdown, by URL. */
const PAGES = Object.fromEntries(Object.keys(COLLECTIONS).flatMap(collection => {
  const directory = join(FRONTEND, 'src', collection)
  return globSync('**/*.md', { cwd: directory }).map(file => {
    const { body } = splitFrontMatter(expandYearSources(file, readFileSync(join(directory, file), 'utf8'), readYears()))
    const markdown = createElement(Markdown, { remarkPlugins: [remarkGfm], rehypePlugins: PAGE_REHYPE_PLUGINS }, body)
    return [pageUrl({ collection, path: pagePathOfFile(file) }), renderToStaticMarkup(markdown)]
  })
}))

const idsOf = html => [...html.matchAll(/ id="([^"]+)"/g)].map(match => match[1])

test('a page is its collection and its path: one URL, one built file, found again from the URL', () => {
  for (const [file, collection, url, html] of [
    ['index.md', 'about', '/about', 'about.html'],
    ['data-sources/europe/index.md', 'about', '/about/data-sources/europe', 'about/data-sources/europe.html'],
    ['index.md', 'guide', '/guide', 'guide.html'],
    ['quiet-parks.md', 'guide', '/guide/quiet-parks', 'guide/quiet-parks.html'],
  ]) {
    const page = { collection, path: pagePathOfFile(file) }
    assert.equal(pageUrl(page), url)
    assert.equal(pageHtmlFile(page), html)
    assert.deepEqual(pageOf(url), page)
    assert.deepEqual(pageOf(`${url}/`), page)
  }
  for (const pathname of ['/', '/guides', '/aboutness', '/guide//x', '/%67uide']) assert.equal(pageOf(pathname), null, pathname)
})

test('a file whose path is not plain, or two files making one page, stop the build with the file named', () => {
  assert.deepEqual(pageFiles('guide', ['index.md', 'quiet-parks-2.md', 'cities/index.md']),
    new Map([['', 'index.md'], ['quiet-parks-2', 'quiet-parks-2.md'], ['cities', 'cities/index.md']]))
  for (const name of ['quiet parks.md', 'Parks.md', 'parks&gardens.md', 'parky-v-praze-č.md', 'a//b.md']) {
    assert.throws(() => pageFiles('guide', [name]), error => error.message.startsWith(`src/guide/${name}: its path`), name)
  }
  assert.throws(() => pageFiles('guide', ['parks.md', 'parks/index.md']),
    /^Error: src\/guide\/parks\/index\.md: makes the same page as src\/guide\/parks\.md$/)
})

test('a section id is its heading in lower case, its words joined by hyphens', () => {
  assert.equal(sectionId('The weather'), 'the-weather')
  assert.equal(sectionId('Credits & terms'), 'credits-terms')
  assert.equal(sectionId('Terrain, ground and weather'), 'terrain-ground-and-weather')
})

test('every Data sources page gets the one-line year scope and other pages do not', () => {
  const expected = 'Unless another map year is named, this page describes the 2026 map.'
  for (const path of ['data-sources', 'data-sources/europe', 'data-sources/europe/cz']) {
    assert.equal(dataSourcesYearScope({ collection: 'about', path }), expected)
  }
  for (const path of ['', 'data-preparation', 'validation', 'news']) {
    assert.equal(dataSourcesYearScope({ collection: 'about', path }), null)
  }
  assert.equal(dataSourcesYearScope({ collection: 'guide', path: 'data-sources' }), null)
})

test('a page without a title or an intro, or with a date that is empty, not ISO or out of order, does not build', () => {
  const meta = lines => splitFrontMatter(`---\n${lines}\n---\nBody`).meta
  assert.deepEqual(meta('title: T\nintro: I\npublished: 2026-12-11\nupdated: 2026-12-12'),
    { title: 'T', intro: 'I', published: '2026-12-11', updated: '2026-12-12' })
  for (const date of ['', '11 December 2026', '2026-12-1', '2026-02-30', '2026-13-01']) {
    assert.throws(() => meta(`title: T\nintro: I\npublished: ${date}`), /not an ISO date/, date)
    assert.throws(() => meta(`title: T\nintro: I\npublished: 2026-12-11\nupdated: ${date}`), /not an ISO date/, date)
  }
  assert.throws(() => meta('title: T\nintro: I\npublished: 2026-12-11\nupdated: 2026-12-10'), /earlier than published/)
  for (const lines of ['intro: I', 'title: T', 'title:\nintro: I', 'title: T\nintro: ']) {
    assert.throws(() => meta(lines), /needs a title and an intro/, lines)
  }
  assert.throws(() => splitFrontMatter('# No front matter'), /needs its front matter/)
})

test('a guide\'s photo comes with its title, author, page and a Creative Commons licence, or the page does not build', () => {
  const meta = lines => splitFrontMatter(`---\ntitle: T\nintro: I\npublished: 2026-12-11\n${lines}\n---\nBody`).meta
  const full = { photo: 'lake.jpg', photo_title: 'A lake', photo_author: 'A. Author', photo_source: 'https://commons.wikimedia.org/wiki/File:Lake.jpg', photo_licence: 'CC BY-SA 2.0' }
  const lines = fields => Object.entries(fields).map(([key, value]) => `${key}: ${value}`).join('\n')
  assert.deepEqual(meta(lines(full)).photo, { file: 'lake.jpg', title: 'A lake', author: 'A. Author',
    source: 'https://commons.wikimedia.org/wiki/File:Lake.jpg', licence: 'CC BY-SA 2.0', licenceUrl: 'https://creativecommons.org/licenses/by-sa/2.0/' })
  assert.equal(meta(lines({ ...full, photo_licence: 'CC0' })).photo.licenceUrl, 'https://creativecommons.org/publicdomain/zero/1.0/')
  assert.equal(meta('').photo, undefined)
  for (const name of Object.keys(full)) {
    assert.throws(() => meta(lines({ ...full, [name]: '' })), /a photo needs photo, photo_title/, name)
    assert.throws(() => meta(lines(Object.fromEntries(Object.entries(full).filter(([key]) => key !== name)))), /a photo needs/, name)
  }
  for (const file of ['.', '../x.jpg', 'Lake.JPG', 'lake']) assert.throws(() => meta(lines({ ...full, photo: file })), /not a picture's file name/, file)
  for (const source of ['http://x.org/a', 'https://?', 'https://localhost/a', 'commons']) {
    assert.throws(() => meta(lines({ ...full, photo_source: source })), /not an https address/, source)
  }
  for (const licence of ['CC BY-NC 2.0', 'CC BY-SA', 'All rights reserved']) {
    assert.throws(() => meta(lines({ ...full, photo_licence: licence })), /is not CC0, CC BY or CC BY-SA/, licence)
  }
  assert.throws(() => splitFrontMatter(`---\ntitle: T\nintro: I\n${lines(full)}\n---\nBody`), /a photo belongs to a dated guide/)
})

test('a page never gives two headings one id', () => {
  for (const [url, html] of Object.entries(PAGES)) {
    const ids = idsOf(html)
    assert.deepEqual(ids.filter((id, at) => ids.indexOf(id) !== at), [], url)
  }
})

test('every link to a section lands on a heading of its page', () => {
  const links = [['the popup', ABOUT_WEATHER]]
  for (const [url, html] of Object.entries(PAGES)) {
    for (const [, href] of html.matchAll(/ href="([^"]*#[^"]*)"/g)) {
      if (href.startsWith('#')) links.push([url, `${url}${href}`])
      else if (pageOf(href.split('#')[0]) !== null) links.push([url, href])
    }
  }
  assert.ok(links.some(([from]) => from === '/about/noise-at-a-point'), 'the weather page lists its sections')
  for (const [from, href] of links) {
    const [path, id] = href.split('#')
    const page = pageOf(path)
    assert.ok(page !== null && PAGES[pageUrl(page)] !== undefined, `${from}: ${href} names no page`)
    assert.ok(idsOf(PAGES[pageUrl(page)]).includes(decodeURIComponent(id)), `${from}: ${href} lands on no heading`)
  }
})

test('every map link on a page opens in dB, the unit the pages quote, and no page dates the served map', () => {
  const months = 'January|February|March|April|May|June|July|August|September|October|November|December'
  for (const [url, html] of Object.entries(PAGES)) {
    for (const [, hash] of html.matchAll(/ href="\/#([^"]*)"/g)) {
      assert.equal(new URLSearchParams(hash.replaceAll('&amp;', '&')).get('m'), 'lden', `${url}: /#${hash}`)
    }
    assert.doesNotMatch(html, new RegExp(`\\b(?:built\\s+in|current\\s+version,?)\\s+(?:${months})\\s+\\d{4}`), url)
  }
})

const template = readFileSync(join(FRONTEND, 'page.html'), 'utf8')
const fixtureGuide = { title: 'Fixture guide', intro: 'A fixture & its intro.', published: '2026-12-11', updated: '2026-12-12',
  photo: { file: 'lake.jpg', title: 'A lake', author: 'A. Author', source: 'https://commons.wikimedia.org/wiki/File:Lake.jpg',
    licence: 'CC BY-SA 2.0', licenceUrl: 'https://creativecommons.org/licenses/by-sa/2.0/' } }
const fixturePages = {
  about: new Map([['', { meta: { title: 'quietmap.org', intro: 'About intro' }, body: 'Text', file: 'src/about/index.md' }]]),
  guide: new Map([
    ['', { meta: { title: 'Quiet Map Guide', intro: 'Guide intro' }, body: '<!-- SUBPAGES -->', file: 'src/guide/index.md' }],
    ['fixture', { meta: fixtureGuide, file: 'src/guide/fixture.md',
      body: '![A park](park.jpg)\n*Map: quietmap.org*\n\n![Alone](alone.jpg)\n\n[On the map](/#lat=50&lng=14&z=15)\n\n| Park | Level |\n|---|---|\n| A | 48 dB |' }],
  ]),
}
/** The build's own renderer, loaded as the build loads it (its components are TSX). */
let renderer, render
before(async () => {
  renderer = await createServer({
    root: FRONTEND, configFile: false, appType: 'custom', esbuild: { jsx: 'automatic' }, logLevel: 'silent',
    server: { middlewareMode: true, hmr: false, watch: null }, optimizeDeps: { noDiscovery: true, include: [] },
  })
  render = await renderer.ssrLoadModule('/scripts/render-page.ts')
})
after(() => renderer.close())
const renderFixture = (collection, path) => render.renderPage(template, { collection, path }, fixturePages)

test('a guide\'s head holds its title, canonical address, description and one Article from its front matter', () => {
  const html = renderFixture('guide', 'fixture')
  assert.match(html, /<title>Fixture guide - quietmap\.org<\/title>/)
  assert.match(html, /<link rel="canonical" href="https:\/\/quietmap\.org\/guide\/fixture"\/>/)
  assert.match(html, /<meta property="og:title" content="Fixture guide - quietmap\.org"\/>/)
  assert.match(html, /<meta name="description" content="A fixture &amp; its intro\."\/>/)
  assert.match(html, /<meta property="og:type" content="article" \/>/)
  assert.match(html, /<meta property="og:image" content="https:\/\/quietmap\.org\/guide\/images\/lake\.jpg"\/>/)
  const jsonLd = [...html.matchAll(/<script type="application\/ld\+json">(.*?)<\/script>/g)].map(match => JSON.parse(match[1]))
  assert.deepEqual(jsonLd, [{
    '@context': 'https://schema.org', '@type': 'Article', headline: 'Fixture guide', description: 'A fixture & its intro.',
    datePublished: '2026-12-11', dateModified: '2026-12-12', mainEntityOfPage: 'https://quietmap.org/guide/fixture',
    publisher: { '@type': 'Organization', name: 'Quiet Map' }, image: 'https://quietmap.org/guide/images/lake.jpg',
  }])
  for (const page of [renderFixture('guide', ''), renderFixture('about', '')]) assert.doesNotMatch(page, /ld\+json|Published/)
})

const CREDIT = String.raw`Photo: <a href="https://commons\.wikimedia\.org/wiki/File:Lake\.jpg" class="underline">A lake</a> by A\. Author, cropped, <a href="https://creativecommons\.org/licenses/by-sa/2\.0/" class="underline">CC BY-SA 2\.0</a>`

test('a guide\'s body: its photo with its credit, its date line, its breadcrumb, its own pictures, a caption under a picture, its map links and tables', () => {
  const html = renderFixture('guide', 'fixture')
  assert.match(html.replace(/<[^>]+>/g, ''), /Published 11 December 2026 · Updated 12 December 2026/)
  assert.match(html, /<a href="\/guide" class="[^"]*">Quiet Map Guide<\/a>/)
  assert.match(html, new RegExp(String.raw`<figure class="[^"]*"><img src="/guide/images/lake\.jpg" alt="A lake" width="1200" height="630" class="[^"]*"/><figcaption class="[^"]*">${CREDIT}</figcaption></figure>`))
  assert.match(html, /<figure><img src="\/guide\/images\/park\.jpg" alt="A park"\/><figcaption>Map: quietmap\.org<\/figcaption><\/figure>/)
  assert.match(html, /<p><img src="\/guide\/images\/alone\.jpg" alt="Alone"\/><\/p>/)
  assert.match(html, /<table>/)
  assert.doesNotMatch(html, / node=/)
  assert.match(html, /<a href="\/#lat=50&amp;lng=14&amp;z=15">On the map<\/a>/)
  assert.match(html, /Back to map/)
})

test('the Guide\'s index lists each guide with its photo, title, intro, date and the photo\'s credit', () => {
  const index = renderFixture('guide', '')
  assert.match(index, /<title>Quiet Map Guide - quietmap\.org<\/title>/)
  assert.match(index, /<link rel="canonical" href="https:\/\/quietmap\.org\/guide"\/>/)
  assert.match(index, /<a href="\/guide\/fixture" class="[^"]*">Fixture guide<\/a><p class="[^"]*">A fixture &amp; its intro\.<\/p><time dateTime="2026-12-11"/)
  assert.match(index, /<img src="\/guide\/images\/lake\.jpg" alt="" width="144" height="96" loading="lazy"/)
  assert.match(index, new RegExp(CREDIT))
})

test('the page list and the sitemap name the map and every page, a guide with its last change', () => {
  assert.deepEqual(JSON.parse(render.pagesJson(fixturePages)), ['/about', '/guide', '/guide/fixture'])
  assert.deepEqual(render.renderSitemap(fixturePages).split('\n').filter(line => line.includes('<url>')), [
    '  <url><loc>https://quietmap.org/</loc></url>',
    '  <url><loc>https://quietmap.org/about</loc></url>',
    '  <url><loc>https://quietmap.org/guide</loc></url>',
    '  <url><loc>https://quietmap.org/guide/fixture</loc><lastmod>2026-12-12</lastmod></url>',
  ])
})

test('llms.txt names the site, then each collection\'s pages in the order its first page links them, the deeper pages last, its text as markdown shows it literally', () => {
  const page = (title, intro, body = '') => ({ meta: { title, intro }, body, file: '' })
  const pages = {
    about: new Map([
      ['', page('quietmap.org', 'About intro', 'See [B](/about/b#part), [A](/about/a) and [B](/about/b).')],
      ['a', page('A', 'A intro')], ['b', page('B [beta]', 'B *intro*')], ['c', page('C', 'C intro')],
      ['region', page('Region', 'Region intro')], ['region/x', page('X', 'X intro')],
    ]),
    guide: fixturePages.guide,
  }
  assert.equal(render.renderLlmsTxt(pages), [
    '# quietmap.org', '', '> About intro', '',
    '## About', '',
    '- [About](https://quietmap.org/about): About intro',
    '- [B \\[beta\\]](https://quietmap.org/about/b): B \\*intro\\*',
    '- [A](https://quietmap.org/about/a): A intro',
    '- [C](https://quietmap.org/about/c): C intro',
    '- [Region](https://quietmap.org/about/region): Region intro', '',
    '## Quiet Map Guide', '',
    '- [Quiet Map Guide](https://quietmap.org/guide): Guide intro',
    '- [Fixture guide](https://quietmap.org/guide/fixture): A fixture & its intro.', '',
    '## Optional', '',
    '- [X](https://quietmap.org/about/region/x): X intro', '',
  ].join('\n'))
})

test('a page showing a picture its collection does not have stops the build with the file named', () => {
  const page = { collection: 'guide', path: 'fixture' }
  assert.throws(() => render.checkPictures(page, renderFixture('guide', 'fixture'), fixturePages),
    /^Error: src\/guide\/fixture\.md: no picture lake\.jpg, park\.jpg, alone\.jpg in public\/guide\/images\/$/)
  const about = { collection: 'about', path: '' }
  render.checkPictures(about, '<img src="/about/images/map-overview.jpg"/>', fixturePages)
})
