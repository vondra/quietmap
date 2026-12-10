// Render the existing article markdown and admitted year sources into the built page template.
import { globSync, readFileSync } from 'node:fs'
import { join } from 'node:path'
import { createElement, Fragment } from 'react'
import { renderToStaticMarkup } from 'react-dom/server'
import AboutPage from '../src/components/AboutPage.tsx'
import { splitFrontMatter } from '../src/lib/about-front-matter.ts'
import { aboutPagePath } from '../src/lib/about-paths.ts'
import { documentTitle } from '../src/utils/page-title.ts'
import { expandYearSources, readYears } from './year-sources.ts'

const directory = new URL('../src/about/', import.meta.url).pathname

export function readArticles() {
  const years = readYears()
  const files = globSync('**/*.md', { cwd: directory }).sort()
  const articles = new Map(files.map(file => {
    const markdown = readFileSync(join(directory, file), 'utf8')
    return [aboutPagePath(file), splitFrontMatter(expandYearSources(file, markdown, years))]
  }))
  const titles = new Map([...articles].map(([path, article]) => [path, article.meta.title]))
  return { articles, titles, files: [directory, ...files.map(file => join(directory, file))] }
}

export function renderArticle(template: string, page: string, { articles, titles }: ReturnType<typeof readArticles>) {
  const { meta, body } = articles.get(page)!
  const title = documentTitle([page ? meta.title : 'About'])
  const head = renderToStaticMarkup(createElement(Fragment, null,
    createElement('title', null, title),
    createElement('link', { rel: 'canonical', href: `https://quietmap.org/about${page ? '/' + page : ''}` }),
    createElement('meta', { property: 'og:title', content: title }),
    createElement('meta', { name: 'description', content: meta.intro }),
    createElement('meta', { property: 'og:description', content: meta.intro }),
  ))
  return template.replace('<html lang="en">', () => '<html lang="' + (meta.lang ?? 'en') + '">')
    .replace('<!-- ARTICLE HEAD -->', () => head)
    .replace('<!-- ARTICLE BODY -->', () => renderToStaticMarkup(createElement(AboutPage, { page, meta, body, titles })))
}
