// An About page's path under /about from its markdown file's path under src/about: the file's path
// without `.md`, `index` naming its directory ('' is the first page, 'europe' a region's); the
// section the popup links to.

/** How to read the popup's weather: the detailed calculation's Weather tables and a source's Share
 *  of time (a section id from `about-sections.ts`). */
export const ABOUT_WEATHER = '/about/noise-at-a-point#the-weather'

export function aboutPagePath(file: string): string {
  return file.replace(/\.md$/, '').replace(/(^|\/)index$/, '')
}

/** The built HTML file for one published About page. */
export function aboutHtmlFile(page: string): string {
  return page ? `about/${page}.html` : 'about.html'
}

/** The page a browser path names under /about (percent-encoding kept, one trailing slash allowed),
 *  or null when the path is not under /about. */
export function aboutPageOf(pathname: string): string | null {
  const match = pathname.match(/^\/about(?:\/([^/].*?))?\/?$/)
  return match ? (match[1] ?? '') : null
}

/** The year scope atop every Data sources page (landing, region and country): their handwritten
 * figures are the 2026 map's whichever year the site shows, so the year is not MAP_YEAR. */
export function dataSourcesYearScope(page: string): string | null {
  return page === 'data-sources' || page.startsWith('data-sources/')
    ? 'Unless another map year is named, this page describes the 2026 map.'
    : null
}
