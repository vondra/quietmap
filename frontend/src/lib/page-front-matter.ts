// A markdown page's front matter and body: the `---` block that opens its markdown holds `key: value`
// lines (title, intro, and a guide's published and updated dates and its photo), as dev4's docs had.
export interface PageMeta {
  title: string
  intro: string
  /** ISO dates (YYYY-MM-DD). */
  published?: string
  updated?: string
  /** A guide's photo of its place: a file in its collection's images, shown in the Guide's list and as the page's
   *  share picture, with its author and licence and the page it was taken from (the licences ask for both). */
  photo?: { file: string; credit: string; source: string }
}

/** The date itself, or an error naming the field: a typo would otherwise publish a wrong date. */
function isoDate(field: string, value: string | undefined): string | undefined {
  if (value === undefined) return undefined
  const date = new Date(`${value}T00:00:00Z`)
  if (!/^\d{4}-\d{2}-\d{2}$/.test(value) || Number.isNaN(date.getTime()) || date.toISOString().slice(0, 10) !== value) {
    throw new Error(`${field}: ${JSON.stringify(value)} is not an ISO date (YYYY-MM-DD)`)
  }
  return value
}

/** A photo's three fields together or none, its source a web address: a photo without its credit breaks its licence. */
function photoOf(fields: Record<string, string>): PageMeta['photo'] {
  const { photo: file, photo_credit: credit, photo_source: source } = fields
  if (file === undefined && credit === undefined && source === undefined) return undefined
  if (!file || !credit || !source) throw new Error('photo needs photo, photo_credit and photo_source')
  if (!/^https:\/\/\S+$/.test(source)) throw new Error(`photo_source: ${JSON.stringify(source)} is not an https address`)
  return { file, credit, source }
}

/** The page's meta and body, or an error naming what is missing or wrong: the build stops on it. */
export function splitFrontMatter(markdown: string): { meta: PageMeta; body: string } {
  const match = markdown.match(/^---\n([\s\S]*?)\n---\n([\s\S]*)$/)
  if (!match) throw new Error('needs its front matter')
  const fields: Record<string, string> = {}
  for (const line of match[1].split('\n')) {
    const field = line.match(/^(\w+):\s*(.*)$/)
    if (field) fields[field[1]] = field[2]
  }
  if (!fields.title || !fields.intro) throw new Error('needs a title and an intro')
  const published = isoDate('published', fields.published)
  const updated = isoDate('updated', fields.updated)
  if (published && updated && updated < published) throw new Error(`updated ${updated} is earlier than published ${published}`)
  const photo = photoOf(fields)
  return { meta: { title: fields.title, intro: fields.intro, published, updated, ...(photo && { photo }) }, body: match[2] }
}

/** An ISO date as the page writes it: "11 December 2026". */
export function readableDate(iso: string): string {
  return new Date(`${iso}T00:00:00Z`).toLocaleDateString('en-GB', { day: 'numeric', month: 'long', year: 'numeric', timeZone: 'UTC' })
}
