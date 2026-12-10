// Build an HTML file for each About URL and serve the same renderer in Vite development.
import { readFileSync } from 'node:fs'
import { createServer, type Plugin, type ViteDevServer } from 'vite'
import { aboutHtmlFile, aboutPageOf } from '../src/lib/about-paths.ts'
import { generateSourceArtifacts } from './generate-datasets.ts'
import { yearFiles } from './year-sources.ts'

const templateFile = new URL('../about.html', import.meta.url)

function loadRenderer(server: ViteDevServer) {
  return server.ssrLoadModule('/scripts/render-about.ts') as Promise<typeof import('./render-about.ts')>
}

export function aboutPages(): Plugin {
  return {
    name: 'about-pages',
    watchChange(id) { if (yearFiles().includes(id)) generateSourceArtifacts() },
    configurePreviewServer(server) {
      server.middlewares.use((request, _response, next) => {
        // Vite finds page.html for /page. The public server also accepts /page/.
        const url = request.url ?? ''
        const path = url.split('?')[0]
        if (path.endsWith('/') && aboutPageOf(path) !== null) request.url = path.slice(0, -1) + url.slice(path.length)
        next()
      })
    },
    configureServer(server) {
      let content: ReturnType<typeof import('./render-about.ts').readArticles> | undefined
      server.watcher.add(yearFiles())
      server.watcher.on('all', () => { content = undefined })
      server.middlewares.use(async (request, response, next) => {
        const page = aboutPageOf((request.url ?? '').split('?')[0])
        if (page === null || page.startsWith('images/')) return next()
        try {
          const { readArticles, renderArticle } = await loadRenderer(server)
          content ??= readArticles()
          if (!content.articles.has(page)) return next()
          const html = renderArticle(readFileSync(templateFile, 'utf8'), page, content)
          response.setHeader('Content-Type', 'text/html; charset=utf-8')
          response.end(await server.transformIndexHtml('/about.html', html))
        } catch (error) { next(error) }
      })
    },
    generateBundle: {
      // Vite has already resolved the template's script and stylesheet to their built URLs.
      order: 'post',
      async handler(_, bundle) {
        const entry = bundle['about.html']
        if (entry?.type !== 'asset' || typeof entry.source !== 'string') throw new Error('Missing About HTML template')
        const template = entry.source
        // Reload the build-time components on a watched build just as Vite reloads the map's components.
        const renderer = await createServer({
          configFile: false, appType: 'custom', esbuild: { jsx: 'automatic' },
          server: { middlewareMode: true, hmr: false, watch: null },
          optimizeDeps: { noDiscovery: true, include: [] },
        })
        try {
          const { readArticles, renderArticle } = await loadRenderer(renderer)
          const content = readArticles()
          for (const file of [...content.files, ...yearFiles()]) this.addWatchFile(file)
          for (const module of renderer.environments.ssr.moduleGraph.idToModuleMap.values()) {
            if (module.file && !module.file.includes('/node_modules/')) this.addWatchFile(module.file)
          }
          for (const page of content.articles.keys()) {
            const source = renderArticle(template, page, content)
            if (!page) entry.source = source
            else this.emitFile({ type: 'asset', fileName: aboutHtmlFile(page), source })
          }
          const paths = ['/', ...Array.from(content.articles.keys(), page => page ? '/about/' + page : '/about')]
          const entries = paths.map(path => '  <url><loc>https://quietmap.org' + path + '</loc></url>')
          const sitemap = ['<?xml version="1.0" encoding="UTF-8"?>',
            '<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">', ...entries, '</urlset>', ''].join('\n')
          this.emitFile({ type: 'asset', fileName: 'sitemap.xml', source: sitemap })
          this.emitFile({ type: 'asset', fileName: 'about-pages.json', source: JSON.stringify([...content.articles.keys()]) })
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
