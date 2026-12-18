// Build an HTML file for each markdown page (About, Guide), the page list, the sitemap and llms.txt, and serve
// the same renderer in Vite development.
import { readFileSync } from 'node:fs'
import { createServer, type Plugin, type ViteDevServer } from 'vite'
import { pageHtmlFile, pageOf } from '../src/lib/page-paths.ts'
import { generateSourceArtifacts } from './generate-datasets.ts'
import { yearFiles } from './year-sources.ts'

const TEMPLATE = 'page.html'
const templateFile = new URL(`../${TEMPLATE}`, import.meta.url)

function loadRenderer(server: ViteDevServer) {
  return server.ssrLoadModule('/scripts/render-page.ts') as Promise<typeof import('./render-page.ts')>
}

export function markdownPages(): Plugin {
  return {
    name: 'markdown-pages',
    watchChange(id) { if (yearFiles().includes(id)) generateSourceArtifacts() },
    configurePreviewServer(server) {
      server.middlewares.use((request, _response, next) => {
        // Vite finds guide.html for /guide. The public server also accepts /guide/.
        const url = request.url ?? ''
        const path = url.split('?')[0]
        if (path.endsWith('/') && pageOf(path) !== null) request.url = path.slice(0, -1) + url.slice(path.length)
        next()
      })
    },
    configureServer(server) {
      let pages: import('./render-page.ts').Pages | undefined
      server.watcher.add(yearFiles())
      server.watcher.on('all', () => { pages = undefined })
      server.middlewares.use(async (request, response, next) => {
        const page = pageOf((request.url ?? '').split('?')[0])
        if (page === null || page.path.startsWith('images/')) return next()
        try {
          const { readPages, renderPage } = await loadRenderer(server)
          pages ??= readPages().pages
          if (!pages[page.collection].has(page.path)) return next()
          const html = renderPage(readFileSync(templateFile, 'utf8'), page, pages)
          response.setHeader('Content-Type', 'text/html; charset=utf-8')
          response.end(await server.transformIndexHtml(`/${TEMPLATE}`, html))
        } catch (error) { next(error) }
      })
    },
    generateBundle: {
      // Vite has already resolved the template's script and stylesheet to their built URLs.
      order: 'post',
      async handler(_, bundle) {
        const entry = bundle[TEMPLATE]
        if (entry?.type !== 'asset' || typeof entry.source !== 'string') throw new Error('Missing page HTML template')
        const template = entry.source
        delete bundle[TEMPLATE]
        // Reload the build-time components on a watched build just as Vite reloads the map's components.
        const renderer = await createServer({
          configFile: false, appType: 'custom', esbuild: { jsx: 'automatic' },
          server: { middlewareMode: true, hmr: false, watch: null },
          optimizeDeps: { noDiscovery: true, include: [] },
        })
        try {
          const { checkPictures, pageIds, pagesJson, readPages, renderLlmsTxt, renderPage, renderSitemap } = await loadRenderer(renderer)
          const { pages, files } = readPages()
          for (const file of [...files, ...yearFiles()]) this.addWatchFile(file)
          for (const module of renderer.environments.ssr.moduleGraph.idToModuleMap.values()) {
            if (module.file && !module.file.includes('/node_modules/')) this.addWatchFile(module.file)
          }
          for (const page of pageIds(pages)) {
            const html = renderPage(template, page, pages)
            checkPictures(page, html, pages)
            this.emitFile({ type: 'asset', fileName: pageHtmlFile(page), source: html })
          }
          this.emitFile({ type: 'asset', fileName: 'sitemap.xml', source: renderSitemap(pages) })
          this.emitFile({ type: 'asset', fileName: 'llms.txt', source: renderLlmsTxt(pages) })
          this.emitFile({ type: 'asset', fileName: 'pages.json', source: pagesJson(pages) })
        } finally { await renderer.close() }
        const mapYear = JSON.parse(readFileSync(new URL('../.generated/map-year.json', import.meta.url), 'utf8')) as string
        if (process.env.MAP_YEAR && process.env.MAP_YEAR !== mapYear) {
          throw new Error(`MAP_YEAR (${process.env.MAP_YEAR}) disagrees with generated map-year.json (${mapYear})`)
        }
        this.emitFile({ type: 'asset', fileName: 'map-year.json', source: JSON.stringify(mapYear) })
      },
    },
  }
}
