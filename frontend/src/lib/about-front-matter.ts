// An About page's front matter and body: the `---` block that opens its markdown holds `key: value`
// lines (title, intro), as dev4's docs had.
export interface AboutMeta {
  title: string
  intro: string
  lang?: string
}

export function splitFrontMatter(markdown: string): { meta: AboutMeta; body: string } {
  const match = markdown.match(/^---\n([\s\S]*?)\n---\n([\s\S]*)$/)
  if (!match) return { meta: { title: '', intro: '' }, body: markdown }
  const fields: Record<string, string> = {}
  for (const line of match[1].split('\n')) {
    const field = line.match(/^(\w+):\s*(.+)$/)
    if (field) fields[field[1]] = field[2]
  }
  return { meta: { title: fields.title ?? '', intro: fields.intro ?? '', lang: /^(en|cs|fr)$/.test(fields.lang) ? fields.lang : undefined }, body: match[2] }
}
