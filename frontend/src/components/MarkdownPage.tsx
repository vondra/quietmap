// Render a published markdown page (About, Guide), its navigation, dates and year-specific source tables into its HTML.
import Markdown, { type Components } from 'react-markdown'
import remarkGfm from 'remark-gfm'
import { readableDate, type GuidePhoto, type PageMeta } from '../lib/page-front-matter'
import { COLLECTIONS, dataSourcesYearScope, pageUrl, picturesUrl, type Collection, type PageId } from '../lib/page-paths'
import { PAGE_REHYPE_PLUGINS } from '../lib/page-sections'

/** The collection's pages by path. */
type Pages = ReadonlyMap<string, { meta: PageMeta }>

/** Where a page lists the pages below it (the regions, a region's countries, the guides); a page without it lists none. */
const SUBPAGES_MARKER = '<!-- SUBPAGES -->'

/** The markdown tree's `node` stays out of the HTML. An image named without a path is one of its
 *  collection's own (public/<collection>/images). An abbreviation (`<abbr title="…">`) is underlined
 *  dotted, as the popup's explained words are, and shows its meaning on hover, focus or tap, as phones
 *  show no title (owner 2026-10-17, -23). */
function proseComponents(collection: Collection): Components {
  return {
    img: ({ node, src, alt, ...props }) => (
      <img src={typeof src === 'string' && !/^(https?:)?\//.test(src) ? picturesUrl(collection) + src : src} alt={alt} {...props} />
    ),
    abbr: ({ title, children }) => (
      <abbr className="about-abbr" data-meaning={title} aria-label={title ? `${String(children)}: ${title}` : undefined}
        tabIndex={0}>
        {children}
      </abbr>
    ),
    table: ({ node, children, ...props }) => (
      <div className="my-3 overflow-x-auto">
        <table {...props}>{children}</table>
      </div>
    ),
  }
}

function Prose({ collection, children }: { collection: Collection; children: string }) {
  return <Markdown remarkPlugins={[remarkGfm]} rehypePlugins={PAGE_REHYPE_PLUGINS} components={proseComponents(collection)}>{children}</Markdown>
}

/** The pages one level below `path`: dated ones newest first, the others by title. */
function subpagesOf(path: string, pages: Pages): [string, PageMeta][] {
  return Array.from(pages, ([other, { meta }]): [string, PageMeta] => [other, meta])
    .filter(([other]) => {
      if (other === path) return false
      const rest = path === '' ? other : other.startsWith(`${path}/`) ? other.slice(path.length + 1) : null
      return rest !== null && !rest.includes('/')
    })
    .sort(([, a], [, b]) => (b.published ?? '').localeCompare(a.published ?? '') || a.title.localeCompare(b.title, 'en'))
}

function SubpagesGrid({ collection, items }: { collection: Collection; items: [string, PageMeta][] }) {
  return (
    <div className="my-6 grid grid-cols-2 gap-2 md:grid-cols-3">
      {items.map(([path, { title }]) => (
        <a key={path} href={pageUrl({ collection, path })}
          className="rounded-lg border border-border px-3 py-2 text-sm font-medium text-foreground transition-colors hover:bg-accent">
          {title}
        </a>
      ))}
    </div>
  )
}

/** Dated pages, each its photo of the place where it has one (with its credit), title, intro and date: a list of
 *  titles alone read the same for every city (the owner, 14 December 2026). */
function ArticleList({ collection, items }: { collection: Collection; items: [string, PageMeta][] }) {
  return (
    <ul className="my-6 list-none space-y-6 pl-0">
      {items.map(([path, { title, intro, published, photo }]) => (
        <li key={path} className="flex gap-4 pl-0">
          {photo && (
            <img src={picturesUrl(collection) + photo.file} alt="" width={144} height={96} loading="lazy"
              className="mt-1 h-[72px] w-[108px] shrink-0 rounded-md object-cover sm:h-[96px] sm:w-[144px]" />
          )}
          <div className="min-w-0">
            <a href={pageUrl({ collection, path })} className="text-base font-medium">{title}</a>
            <p className="my-1">{intro}</p>
            {published && <time dateTime={published} className="text-xs">{readableDate(published)}</time>}
            {photo && <p className="mt-1 mb-0 text-xs text-muted-foreground"><PhotoCredit photo={photo} /></p>}
          </div>
        </li>
      ))}
    </ul>
  )
}

/** What the photo's licence asks wherever it is shown: its title linked to its page, its author, that it was
 *  cropped, and the licence linked. */
function PhotoCredit({ photo }: { photo: GuidePhoto }) {
  return <>Photo: <a href={photo.source} className="underline">{photo.title}</a> by {photo.author}, cropped, <a href={photo.licenceUrl} className="underline">{photo.licence}</a></>
}

/** A dated page's line under its title. */
function DateLine({ published, updated }: { published: string; updated?: string }) {
  return (
    <p className="mb-4 text-xs text-muted-foreground">
      Published <time dateTime={published}>{readableDate(published)}</time>
      {updated && <> · Updated <time dateTime={updated}>{readableDate(updated)}</time></>}
    </p>
  )
}

/** The pages above `path` and itself: the first page, a region, a country. */
function breadcrumb(path: string, pages: Pages): [string, string][] {
  const parts = path ? path.split('/') : []
  return ['', ...parts.map((_, at) => parts.slice(0, at + 1).join('/'))]
    .filter(crumb => pages.has(crumb))
    .map(crumb => [crumb, pages.get(crumb)!.meta.title])
}

export default function MarkdownPage({ page, meta, body, pages }: { page: PageId; meta: PageMeta; body: string; pages: Pages }) {
  const { collection, path } = page
  const crumbs = breadcrumb(path, pages)
  const scopeNote = dataSourcesYearScope(page)
  const [before, after] = body.includes(SUBPAGES_MARKER) ? body.split(SUBPAGES_MARKER) : [body, null]
  return (
    <main className="h-full overflow-y-auto bg-background">
      <div className="mx-auto max-w-2xl px-6 py-12">
        <a href="/" className="mb-6 inline-block text-sm text-primary hover:underline">&larr; Back to map</a>
        {crumbs.length > 1 && (
          <nav className="mb-4 flex flex-wrap items-center gap-1 text-sm text-muted-foreground">
            {crumbs.map(([crumb, title], at) => (
              <span key={crumb}>
                {at > 0 && <span className="mx-1">/</span>}
                {at < crumbs.length - 1
                  ? <a href={pageUrl({ collection, path: crumb })} className="text-primary hover:underline">{title}</a>
                  : <span className="font-medium text-foreground">{title}</span>}
              </span>
            ))}
          </nav>
        )}
        {path === '' ? (
          <h1 className="mb-4 flex items-center gap-3">
            <img src="/favicon.svg" alt="" className="size-14 shrink-0" />
            <span className="text-4xl font-semibold tracking-[-0.04em] text-foreground">{meta.title}</span>
          </h1>
        ) : (
          <h1 className="mb-2 text-3xl font-bold text-foreground">{meta.title}</h1>
        )}
        {meta.published && <DateLine published={meta.published} updated={meta.updated} />}
        {meta.intro && <p className="mb-6 text-lg text-muted-foreground">{meta.intro}</p>}
        {path !== '' && meta.photo && (
          <figure className="mb-8">
            <img src={picturesUrl(collection) + meta.photo.file} alt={meta.photo.title} width={1200} height={630}
              className="h-auto w-full rounded-lg" />
            <figcaption className="mt-2 text-xs text-muted-foreground"><PhotoCredit photo={meta.photo} /></figcaption>
          </figure>
        )}
        {scopeNote && <p className="mb-6 text-sm text-muted-foreground">{scopeNote}</p>}
        <div className="about-prose">
          <Prose collection={collection}>{before}</Prose>
          {after !== null && (
            <>
              {COLLECTIONS[collection].dated
                ? <ArticleList collection={collection} items={subpagesOf(path, pages)} />
                : <SubpagesGrid collection={collection} items={subpagesOf(path, pages)} />}
              <Prose collection={collection}>{after}</Prose>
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
