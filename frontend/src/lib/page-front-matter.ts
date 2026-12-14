// A markdown page's front matter and body: the `---` block that opens its markdown holds `key: value`
// lines (title, intro, and a guide's published and updated dates and its photo), as dev4's docs had.
export interface PageMeta {
  title: string
  intro: string
  /** ISO dates (YYYY-MM-DD). */
  published?: string
  updated?: string
  /** A guide's photo of its place, cropped to a share card's 1200 x 630: a file in its collection's images, shown
   *  at the top of the guide, in the Guide's list and as the page's share picture, each time with what its licence
   *  asks: the work's title and author, its page, that it was cropped, and the licence with its address. */
  photo?: GuidePhoto
}

export interface GuidePhoto { file: string; title: string; author: string; source: string; licence: string; licenceUrl: string }

/** A Creative Commons licence's address from its short name (as Wikimedia Commons writes it). */
function licenceUrl(licence: string): string {
  if (licence === 'CC0') return 'https://creativecommons.org/publicdomain/zero/1.0/'
  const cc = licence.match(/^CC (BY|BY-SA) (\d\.\d)$/)
  if (!cc) throw new Error(`photo_licence: ${JSON.stringify(licence)} is not CC0, CC BY or CC BY-SA with its version`)
  return `https://creativecommons.org/licenses/${cc[1].toLowerCase()}/${cc[2]}/`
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

const PHOTO_FIELDS = ['photo', 'photo_title', 'photo_author', 'photo_source', 'photo_licence'] as const

/** A photo's fields all together or none, its file a plain image name, its page an https address on a host: a photo
 *  without its credit breaks its licence. */
function photoOf(fields: Record<string, string>): GuidePhoto | undefined {
  if (PHOTO_FIELDS.every(name => fields[name] === undefined)) return undefined
  if (PHOTO_FIELDS.some(name => !fields[name])) throw new Error(`a photo needs ${PHOTO_FIELDS.join(', ')}`)
  const { photo: file, photo_title: title, photo_author: author, photo_source: source, photo_licence: licence } = fields
  if (!/^[a-z0-9-]+\.(jpg|png|webp)$/.test(file)) throw new Error(`photo: ${JSON.stringify(file)} is not a picture's file name`)
  if (!URL.canParse(source) || new URL(source).protocol !== 'https:' || !new URL(source).hostname.includes('.')) {
    throw new Error(`photo_source: ${JSON.stringify(source)} is not an https address`)
  }
  return { file, title, author, source, licence, licenceUrl: licenceUrl(licence) }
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
  if (photo && !published) throw new Error('a photo belongs to a dated guide')
  return { meta: { title: fields.title, intro: fields.intro, published, updated, ...(photo && { photo }) }, body: match[2] }
}

/** An ISO date as the page writes it: "11 December 2026". */
export function readableDate(iso: string): string {
  return new Date(`${iso}T00:00:00Z`).toLocaleDateString('en-GB', { day: 'numeric', month: 'long', year: 'numeric', timeZone: 'UTC' })
}
