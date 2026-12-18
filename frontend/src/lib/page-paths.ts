// A markdown page is known by its collection (src/<collection>/, served under /<collection>) and its
// path there: the markdown file's path without `.md`, `index` naming its directory ('' is the
// collection's first page, 'europe' a region's). From the two come its URL, canonical URL and built
// HTML file, its name and the pages below it; and the About section the popup links to.
import type { PageMeta } from './page-front-matter.ts'

export type Collection = 'about' | 'guide'

/** The collections: whether a collection's pages but its first are dated articles (a published date,
 *  listed newest first), and the document title of its first page where that is not its heading's
 *  (the About heading is the site's name). */
export const COLLECTIONS: Record<Collection, { dated: boolean; firstPageTitle?: string }> = {
  about: { dated: false, firstPageTitle: 'About' },
  guide: { dated: true },
}

export interface PageId {
  collection: Collection
  path: string
}

/** A page's name where it stands for itself (its document title, a list of pages): its heading, or
 *  its collection's first-page title. */
export function pageName({ collection, path }: PageId, meta: PageMeta): string {
  return path ? meta.title : COLLECTIONS[collection].firstPageTitle ?? meta.title
}

/** The pages one level below `path` in a collection's pages: dated ones newest first, the others by title. */
export function subpagesOf(path: string, pages: ReadonlyMap<string, { meta: PageMeta }>): [string, PageMeta][] {
  return Array.from(pages, ([other, { meta }]): [string, PageMeta] => [other, meta])
    .filter(([other]) => {
      if (other === path) return false
      const rest = path === '' ? other : other.startsWith(`${path}/`) ? other.slice(path.length + 1) : null
      return rest !== null && !rest.includes('/')
    })
    .sort(([, a], [, b]) => (b.published ?? '').localeCompare(a.published ?? '') || a.title.localeCompare(b.title, 'en'))
}

/** The site's address, which every canonical URL starts with. */
export const SITE_ORIGIN = 'https://quietmap.org'

/** How to read the popup's weather: the detailed calculation's Weather tables and a source's Share
 *  of time (a section id from `page-sections.ts`). */
export const ABOUT_WEATHER = '/about/noise-at-a-point#the-weather'

export function pagePathOfFile(file: string): string {
  return file.replace(/\.md$/, '').replace(/(^|\/)index$/, '')
}

/** A file's path under its collection: lower-case ASCII letters, digits and hyphens, so that a page's
 *  URL is the same string the browser sends, in the server's list and in the sitemap. */
const PAGE_FILE = /^([a-z0-9-]+\/)*[a-z0-9-]+\.md$/

/** A collection's markdown files (their paths under src/<collection>) by the page each makes; a name
 *  that is not plain, or two files that make one page (`x.md`, `x/index.md`), stop the build. */
export function pageFiles(collection: Collection, names: string[]): Map<string, string> {
  const files = new Map<string, string>()
  for (const name of names) {
    const path = pagePathOfFile(name)
    const problem = !PAGE_FILE.test(name) ? 'its path is not lower-case letters, digits and hyphens'
      : files.has(path) ? `makes the same page as src/${collection}/${files.get(path)}` : null
    if (problem) throw new Error(`src/${collection}/${name}: ${problem}`)
    files.set(path, name)
  }
  return files
}

export function pageUrl({ collection, path }: PageId): string {
  return path ? `/${collection}/${path}` : `/${collection}`
}

export function canonicalUrl(page: PageId): string {
  return SITE_ORIGIN + pageUrl(page)
}

/** Where a collection's own pictures are served from (public/<collection>/images). */
export function picturesUrl(collection: Collection): string {
  return `/${collection}/images/`
}

/** The built HTML file for one published page. */
export function pageHtmlFile({ collection, path }: PageId): string {
  return path ? `${collection}/${path}.html` : `${collection}.html`
}

const PAGE_PATHNAME = new RegExp(`^/(${Object.keys(COLLECTIONS).join('|')})(?:/([^/].*?))?/?$`)

/** The page a browser path names (percent-encoding kept, one trailing slash allowed), or null when
 *  the path is under no collection. */
export function pageOf(pathname: string): PageId | null {
  const match = pathname.match(PAGE_PATHNAME)
  return match ? { collection: match[1] as Collection, path: match[2] ?? '' } : null
}

/** The year scope atop every Data sources page (landing, region and country): their handwritten
 * figures are the 2026 map's whichever year the site shows, so the year is not MAP_YEAR. */
export function dataSourcesYearScope({ collection, path }: PageId): string | null {
  return collection === 'about' && (path === 'data-sources' || path.startsWith('data-sources/'))
    ? 'Unless another map year is named, this page describes the 2026 map.'
    : null
}
