// Render the published article, navigation and year-specific source tables into its HTML.
import Markdown, { type Components } from 'react-markdown'
import remarkGfm from 'remark-gfm'
import type { AboutMeta } from '../lib/about-front-matter'
import { dataSourcesYearScope } from '../lib/about-paths'
import { ABOUT_REHYPE_PLUGINS } from '../lib/about-sections'

type Titles = ReadonlyMap<string, string>

/** Where a page lists the pages below it (the regions, a region's countries); a page without it lists none. */
const SUBPAGES_MARKER = '<!-- SUBPAGES -->'

/** An image named without a path is one of the About pages' own (public/about/images). An
 *  abbreviation (`<abbr title="…">`) is underlined dotted, as the popup's explained words are, and
 *  shows its meaning on hover, focus or tap, as phones show no title (owner 2026-10-17, -23). */
const COMPONENTS: Components = {
  img: ({ src, alt, ...props }) => (
    <img src={typeof src === 'string' && !/^(https?:)?\//.test(src) ? `/about/images/${src}` : src} alt={alt} {...props} />
  ),
  abbr: ({ title, children }) => (
    <abbr className="about-abbr" data-meaning={title} aria-label={title ? `${String(children)}: ${title}` : undefined}
      tabIndex={0}>
      {children}
    </abbr>
  ),
  table: ({ children, ...props }) => (
    <div className="my-3 overflow-x-auto">
      <table {...props}>{children}</table>
    </div>
  ),
}

function Prose({ children }: { children: string }) {
  return <Markdown remarkPlugins={[remarkGfm]} rehypePlugins={ABOUT_REHYPE_PLUGINS} components={COMPONENTS}>{children}</Markdown>
}

/** The pages one level below `page`, by title. */
function subpagesOf(page: string, titles: Titles): [string, string][] {
  return [...titles]
    .filter(([path]) => {
      if (path === page) return false
      const rest = page === '' ? path : path.startsWith(`${page}/`) ? path.slice(page.length + 1) : null
      return rest !== null && !rest.includes('/')
    })
    .sort(([, a], [, b]) => a.localeCompare(b, 'en'))
}

function SubpagesGrid({ items }: { items: [string, string][] }) {
  return (
    <div className="my-6 grid grid-cols-2 gap-2 md:grid-cols-3">
      {items.map(([path, title]) => (
        <a key={path} href={`/about/${path}`}
          className="rounded-lg border border-border px-3 py-2 text-sm font-medium text-foreground transition-colors hover:bg-accent">
          {title}
        </a>
      ))}
    </div>
  )
}

/** The pages above `page` and itself: the first page, a region, a country. */
function breadcrumb(page: string, titles: Titles): [string, string][] {
  const parts = page ? page.split('/') : []
  return ['', ...parts.map((_, at) => parts.slice(0, at + 1).join('/'))]
    .filter(path => titles.has(path))
    .map(path => [path, titles.get(path)!])
}

export default function AboutPage({ page, meta, body, titles }: { page: string; meta: AboutMeta; body: string; titles: Titles }) {
  const crumbs = breadcrumb(page, titles)
  const scopeNote = dataSourcesYearScope(page)
  const [before, after] = body.includes(SUBPAGES_MARKER) ? body.split(SUBPAGES_MARKER) : [body, null]
  return (
    <main className="h-full overflow-y-auto bg-background">
      <div className="mx-auto max-w-2xl px-6 py-12">
        <a href="/" className="mb-6 inline-block text-sm text-primary hover:underline">&larr; Back to map</a>
        {crumbs.length > 1 && (
          <nav className="mb-4 flex flex-wrap items-center gap-1 text-sm text-muted-foreground">
            {crumbs.map(([path, title], at) => (
              <span key={path}>
                {at > 0 && <span className="mx-1">/</span>}
                {at < crumbs.length - 1
                  ? <a href={path ? `/about/${path}` : '/about'} className="text-primary hover:underline">{title}</a>
                  : <span className="font-medium text-foreground">{title}</span>}
              </span>
            ))}
          </nav>
        )}
        {page === '' ? (
          <h1 className="mb-4 flex items-center gap-3">
            <img src="/favicon.svg" alt="" className="size-14 shrink-0" />
            <span className="text-4xl font-semibold tracking-[-0.04em] text-foreground">{meta.title}</span>
          </h1>
        ) : (
          <h1 className="mb-2 text-3xl font-bold text-foreground">{meta.title}</h1>
        )}
        {meta.intro && <p className="mb-6 text-lg text-muted-foreground">{meta.intro}</p>}
        {scopeNote && <p className="mb-6 text-sm text-muted-foreground">{scopeNote}</p>}
        <div className="about-prose">
          <Prose>{before}</Prose>
          {after !== null && (
            <>
              <SubpagesGrid items={subpagesOf(page, titles)} />
              <Prose>{after}</Prose>
            </>
          )}
        </div>
        <footer className="mt-12 flex items-center justify-between border-t border-border pt-6 text-sm text-muted-foreground/60">
          <a href="/about" className="hover:underline">quietmap.org</a>
          <a data-about-contact href="/about#contact-status" className="hover:underline">Contact</a>
        </footer>
      </div>
    </main>
  )
}
