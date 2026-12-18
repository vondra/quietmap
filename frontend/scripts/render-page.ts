// Read every collection's markdown with the admitted year sources, and render a page into the built
// page template, the list of pages the server opens, the sitemap and llms.txt.
import { existsSync, globSync, readFileSync } from 'node:fs'
import { join } from 'node:path'
import { createElement, Fragment } from 'react'
import { renderToStaticMarkup } from 'react-dom/server'
import MarkdownPage from '../src/components/MarkdownPage.tsx'
import { splitFrontMatter, type PageMeta } from '../src/lib/page-front-matter.ts'
import { canonicalUrl, COLLECTIONS, pageFiles, pageName, pageUrl, picturesUrl, SITE_ORIGIN, subpagesOf, type Collection, type PageId } from '../src/lib/page-paths.ts'
import { documentTitle } from '../src/utils/page-title.ts'
import { escapeMarkdown, expandYearSources, readYears } from './year-sources.ts'

const FRONTEND_DIRECTORY = new URL('..', import.meta.url).pathname

/** A page as read: `file` names its markdown in errors. */
export type Pages = Record<Collection, Map<string, { meta: PageMeta; body: string; file: string }>>

/** Every collection's pages by path, and the files they were read from; a page that cannot be
 *  published stops the build with its file named. A dated collection's page but its first has a
 *  published date, and no other page has one. */
export function readPages(): { pages: Pages; files: string[] } {
  const years = readYears()
  const files: string[] = []
  const pages = {} as Pages
  for (const collection of Object.keys(COLLECTIONS) as Collection[]) {
    const directory = join(FRONTEND_DIRECTORY, 'src', collection)
    const names = globSync('**/*.md', { cwd: directory }).sort()
    files.push(directory, ...names.map(name => join(directory, name)))
    pages[collection] = new Map(Array.from(pageFiles(collection, names), ([path, name]) => {
      const file = `src/${collection}/${name}`
      const dated = COLLECTIONS[collection].dated && path !== ''
      try {
        const page = splitFrontMatter(expandYearSources(name, readFileSync(join(directory, name), 'utf8'), years))
        if (Boolean(page.meta.published) !== dated || (page.meta.updated && !dated)) {
          throw new Error(dated ? 'needs its published date' : 'takes no published or updated date')
        }
        return [path, { ...page, file }]
      } catch (error) { throw new Error(`${file}: ${(error as Error).message}`) }
    }))
  }
  return { pages, files }
}

/** Stops the build when a rendered page shows one of its collection's pictures that is not there. */
export function checkPictures(page: PageId, html: string, pages: Pages): void {
  const prefix = picturesUrl(page.collection)
  const missing = Array.from(html.matchAll(new RegExp(`src="${prefix}([^"]+)"`, 'g')), match => match[1])
    .filter(name => !existsSync(join(FRONTEND_DIRECTORY, 'public', prefix, decodeURI(name))))
  if (missing.length) throw new Error(`${pages[page.collection].get(page.path)!.file}: no picture ${missing.join(', ')} in public${prefix}`)
}

/** Every page, collection by collection, in its files' order. */
export function pageIds(pages: Pages): PageId[] {
  return (Object.keys(pages) as Collection[]).flatMap(collection => Array.from(pages[collection].keys(), path => ({ collection, path })))
}

/** The URLs of every page, the list the server opens. */
export function pagesJson(pages: Pages): string {
  return JSON.stringify(pageIds(pages).map(pageUrl))
}

/** The map and every page; a dated page with its last change. The paths are plain (pageFiles), so a
 *  URL needs no XML escaping. */
export function renderSitemap(pages: Pages): string {
  const entry = (url: string, lastmod?: string) => `  <url><loc>${url}</loc>${lastmod ? `<lastmod>${lastmod}</lastmod>` : ''}</url>`
  const entries = pageIds(pages).map(page => {
    const { meta } = pages[page.collection].get(page.path)!
    return entry(canonicalUrl(page), meta.updated ?? meta.published)
  })
  return ['<?xml version="1.0" encoding="UTF-8"?>', '<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">',
    entry(`${SITE_ORIGIN}/`), ...entries, '</urlset>', ''].join('\n')
}

/** The site for a reader that runs no script (an AI assistant), in the llms.txt convention: the About
 *  index's title and intro; each collection's first page and the pages a level below it in the order a
 *  reader of the first page meets their links, the unlinked ones after, each with its intro; then the
 *  deeper pages (regions, countries) as the optional rest, in the order the pages' own lists show them. */
export function renderLlmsTxt(pages: Pages): string {
  const entry = (collection: Collection, path: string, meta: PageMeta) =>
    `- [${escapeMarkdown(pageName({ collection, path }, meta))}](${canonicalUrl({ collection, path })}): ${escapeMarkdown(meta.intro)}`
  const below = (collection: Collection, path: string): string[] =>
    subpagesOf(path, pages[collection]).flatMap(([sub, meta]) => [entry(collection, sub, meta), ...below(collection, sub)])
  const collections = Object.keys(pages) as Collection[]
  const sections = collections.flatMap(collection => {
    const { meta, body } = pages[collection].get('')!
    const linked = Array.from(body.matchAll(new RegExp(`\\]\\(/${collection}/([a-z0-9-]+)[)#]`, 'g')), match => match[1])
    const rank = (path: string) => { const at = linked.indexOf(path); return at < 0 ? linked.length : at }
    const top = subpagesOf('', pages[collection]).sort(([a], [b]) => rank(a) - rank(b))
    return [`## ${escapeMarkdown(pageName({ collection, path: '' }, meta))}`, '', entry(collection, '', meta),
      ...top.map(([path, sub]) => entry(collection, path, sub)), '']
  })
  const optional = collections.flatMap(collection => subpagesOf('', pages[collection]).flatMap(([path]) => below(collection, path)))
  const { meta } = pages.about.get('')!
  return [`# ${escapeMarkdown(meta.title)}`, '', `> ${escapeMarkdown(meta.intro)}`, '', ...sections, '## Optional', '', ...optional, ''].join('\n')
}

/** A dated page's schema.org Article, from its front matter only; `<` escaped, as it sits in a script. */
function articleJsonLd(meta: PageMeta, canonical: string, image: string | undefined): string {
  return JSON.stringify({
    '@context': 'https://schema.org', '@type': 'Article', headline: meta.title, description: meta.intro,
    datePublished: meta.published, dateModified: meta.updated ?? meta.published, mainEntityOfPage: canonical,
    publisher: { '@type': 'Organization', name: 'Quiet Map' }, image,
  }).replace(/</g, '\\u003c')
}

export function renderPage(template: string, page: PageId, pages: Pages) {
  const collection = pages[page.collection]
  const { meta, body } = collection.get(page.path)!
  const title = documentTitle([pageName(page, meta)])
  const canonical = canonicalUrl(page)
  // The photo's address as a link's preview or a search result fetches it.
  const image = meta.photo && SITE_ORIGIN + picturesUrl(page.collection) + meta.photo.file
  const head = renderToStaticMarkup(createElement(Fragment, null,
    createElement('title', null, title),
    createElement('link', { rel: 'canonical', href: canonical }),
    createElement('meta', { property: 'og:title', content: title }),
    createElement('meta', { name: 'description', content: meta.intro }),
    createElement('meta', { property: 'og:description', content: meta.intro }),
    image && createElement('meta', { property: 'og:image', content: image }),
    meta.published && createElement('script', {
      type: 'application/ld+json', dangerouslySetInnerHTML: { __html: articleJsonLd(meta, canonical, image) },
    }),
  ))
  return template.replace('<!-- PAGE HEAD -->', () => head)
    .replace('<!-- PAGE BODY -->', () => renderToStaticMarkup(createElement(MarkdownPage, { page, meta, body, pages: collection })))
}
