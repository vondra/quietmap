// The accounts in SQLite (node:sqlite, ./database.ts): the sign-in links mailed with their codes, the
// sessions, each account's place names and recent places (frontend/src/lib/place-rules.ts), and its
// recordings and photos (./media-store.ts). Tokens, and the challenge a page
// that asked for a link types its code with, are 32 random bytes, and only their SHA-256 is kept, so the
// database alone signs nobody in. A link's six-digit code, which a million tries would find from its
// SHA-256, is kept as an HMAC of its challenge's SHA-256 and itself, so that equal codes differ, under a
// key in a file of its own beside the database (`<database>-code-key`), made once and readable by the
// server's user alone. The backups copy the database and the media, not that file: a copy of them gives
// no code away, and a code outlives a restart. Every change that must not half happen is one transaction.
import { createHmac, randomBytes, randomInt, timingSafeEqual } from 'node:crypto'
import { existsSync, linkSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import type { DatabaseSync } from 'node:sqlite'
import { bindPlaceTitles, historyOrder, mergedTitles, nearestPlace, readPointLevels, withTitleAt, type PlaceTitle, type RecentPlace } from '../../../frontend/src/lib/place-rules.ts'
import type { Point } from '../../../frontend/src/lib/coordinates.ts'
import { LINK_MS } from '../../../frontend/src/lib/sign-in-code.ts'
import { DAY_MS, HOUR_MS } from '../time.ts'
import { openAccountsDatabase, sha256, transaction } from './database.ts'
import { MediaStore, mediaDirectories, type MediaStoreOptions } from './media-store.ts'

/** Links mailed to one address in an hour. */
const LINKS_AN_ADDRESS_AN_HOUR = 3
/** Wrong codes that end a code, typed only with its challenge, so only by the page that asked for it; its
 *  link stays. A code is one of a million, so five guesses find one code in 200,000 attacked: one in 67,000
 *  for a batch of an address's three links of an hour, one in 4,000 for the 50 mails of a day. Those
 *  counters are softer than they read: a link used frees its address's place among the three, and the
 *  day's mails are counted in the server's process, from zero again after a restart. */
export const WRONG_CODES_A_CODE = 5
/** A code as the page sends it: six ASCII digits. */
export const CODE_FORM = /^[0-9]{6}$/
/** A token or a challenge: 32 random bytes in base64url. */
export const SECRET_FORM = /^[\w-]{43}$/
/** A session lasts this long after the day it was last used. */
export const SESSION_MS = 180 * DAY_MS

/** A token or a challenge, of SECRET_FORM. */
export const newSecret = () => randomBytes(32).toString('base64url')
const newCode = () => String(randomInt(1_000_000)).padStart(6, '0')

/** The key in `file`, made the first time: written whole beside it, then linked in, so that a crash
 *  leaves no short key and two servers starting at once keep the first one made. */
function codeKey(file: string): Buffer {
  if (!existsSync(file)) {
    const part = `${file}.${randomBytes(6).toString('hex')}.part`
    writeFileSync(part, randomBytes(32), { mode: 0o600 })
    try {
      linkSync(part, file)
    } catch (error) {
      if ((error as NodeJS.ErrnoException).code !== 'EEXIST') throw error
    } finally {
      rmSync(part, { force: true })
    }
  }
  return readFileSync(file)
}

export interface Places {
  titles: PlaceTitle[]
  recent: RecentPlace[]
}

export interface SessionUser {
  id: number
  email: string
  /** This use renewed the session (at most daily), so its cookie is sent anew. */
  renewed: boolean
}

export class AccountStore {
  readonly #db: DatabaseSync
  readonly #codeKey: Buffer
  /** The account's recordings and photos, and the takes without an account. */
  readonly media: MediaStore

  /** The files beside the database are made before it opens (SQLite makes no directory); a start that
   *  fails leaves the database closed. */
  constructor(path: string, mediaOptions: MediaStoreOptions = {}) {
    const directories = mediaDirectories(path)
    this.#codeKey = codeKey(`${path}-code-key`)
    this.#db = openAccountsDatabase(path)
    try {
      this.media = new MediaStore(this.#db, directories, mediaOptions)
      // A database from before the names had anchors gets them, its names bound to them in the same
      // transaction; a rollback to an older server can also leave new names without anchors.
      this.#transaction(() => {
        if (!this.#db.prepare('PRAGMA table_info(place_titles)').all().some(column => column.name === 'anchor_lat')) {
          this.#db.exec('ALTER TABLE place_titles ADD COLUMN anchor_lat REAL; ALTER TABLE place_titles ADD COLUMN anchor_lng REAL')
        }
        for (const row of this.#db.prepare('SELECT DISTINCT user_id FROM place_titles WHERE anchor_lat IS NULL').all()) {
          const id = Number(row.user_id)
          const { titles, recent } = this.places(id)
          this.#writeTitles(id, bindPlaceTitles(titles, recent))
        }
      })
      this.forgetEnded(Date.now())
    } catch (error) {
      this.#db.close()
      throw error
    }
  }

  close(): void {
    this.#db.close()
  }

  #transaction<T>(run: () => T): T {
    return transaction(this.#db, run)
  }

  /** The code's HMAC with its challenge's SHA-256, a fixed 64 hex digits ahead of it. */
  #codeHmac(challengeSha256: string, code: string): string {
    return createHmac('sha256', this.#codeKey).update(challengeSha256).update(code).digest('hex')
  }

  /** A new link for `email`: its token and code for the mail, and the challenge its code is typed with on
   *  the page that asked; null when the address had its links this hour. */
  requestLink(email: string, now: number): { token: string, code: string, challenge: string } | null {
    return this.#transaction(() => {
      const { count } = this.#db.prepare('SELECT count(*) AS count FROM login_links WHERE email = ? AND created_at > ?')
        .get(email, now - HOUR_MS) as { count: number }
      if (count >= LINKS_AN_ADDRESS_AN_HOUR) return null
      const link = { token: newSecret(), code: newCode(), challenge: newSecret() }
      const challengeSha256 = sha256(link.challenge)
      this.#db.prepare('INSERT INTO login_links (token_sha256, email, created_at, expires_at, challenge_sha256, code_hmac) VALUES (?, ?, ?, ?, ?, ?)')
        .run(sha256(link.token), email, now, now + LINK_MS, challengeSha256, this.#codeHmac(challengeSha256, link.code))
      return link
    })
  }

  /** A link whose mail could not be sent: it neither works nor counts. */
  forgetLink(token: string): void {
    this.#db.prepare('DELETE FROM login_links WHERE token_sha256 = ?').run(sha256(token))
  }

  /** Forgets the addresses that asked for a link over an hour ago and the sessions that ended: a
   *  link never used leaves nothing behind; and what of the items ended (MediaStore.forgetEnded). */
  forgetEnded(now: number): void {
    this.#db.prepare('DELETE FROM login_links WHERE created_at <= ?').run(now - HOUR_MS)
    this.#db.prepare('DELETE FROM sessions WHERE expires_at <= ?').run(now)
    this.media.forgetEnded(now)
  }

  /** The address a link signs in, while it works. */
  linkEmail(token: string, now: number): string | null {
    const row = this.#db.prepare('SELECT email FROM login_links WHERE token_sha256 = ? AND expires_at > ?')
      .get(sha256(token), now) as { email: string } | undefined
    return row?.email ?? null
  }

  /** A new session's token for `email`'s account, made at its first sign-in. */
  #newSession(email: string, now: number): string {
    this.#db.prepare('INSERT INTO users (email, created_at) VALUES (?, ?) ON CONFLICT (email) DO NOTHING').run(email, now)
    const { id } = this.#db.prepare('SELECT id FROM users WHERE email = ?').get(email) as { id: number }
    const session = newSecret()
    this.#db.prepare('INSERT INTO sessions (token_sha256, user_id, expires_at) VALUES (?, ?, ?)')
      .run(sha256(session), id, now + SESSION_MS)
    return session
  }

  /** Uses a link once, and its code with it: a new session's token for its address's account, or null.
   *  A token that names no link takes no write lock. */
  useLink(token: string, now: number): string | null {
    if (this.linkEmail(token, now) == null) return null
    return this.#transaction(() => {
      const row = this.#db.prepare('DELETE FROM login_links WHERE token_sha256 = ? AND expires_at > ? RETURNING email')
        .get(sha256(token), now) as { email: string } | undefined
      return row ? this.#newSession(row.email, now) : null
    })
  }

  /** Uses the link of `challenge` by its `code`, once, as `useLink` does: a new session's token, or null.
   *  A wrong code is a miss of that link alone, whose WRONG_CODES_A_CODEth ends the code and leaves the
   *  link. A challenge without a code that works takes no write lock. */
  useCode(challenge: string, code: string, now: number): string | null {
    const challengeSha256 = sha256(challenge)
    const working = this.#db.prepare(`SELECT token_sha256 AS token, email, code_hmac AS hmac FROM login_links
      WHERE challenge_sha256 = ? AND code_hmac IS NOT NULL AND expires_at > ?`)
    if (!working.get(challengeSha256, now)) return null
    return this.#transaction(() => {
      const link = working.get(challengeSha256, now) as { token: string, email: string, hmac: string } | undefined
      if (!link) return null
      if (timingSafeEqual(Buffer.from(this.#codeHmac(challengeSha256, code), 'hex'), Buffer.from(link.hmac, 'hex'))) {
        this.#db.prepare('DELETE FROM login_links WHERE token_sha256 = ?').run(link.token)
        return this.#newSession(link.email, now)
      }
      this.#db.prepare('UPDATE login_links SET wrong_codes = wrong_codes + 1, code_hmac = CASE WHEN wrong_codes + 1 < ? THEN code_hmac ELSE NULL END WHERE token_sha256 = ?')
        .run(WRONG_CODES_A_CODE, link.token)
      return null
    })
  }

  /** The account a session signs in, while it lasts, renewed for its whole length at most daily. */
  sessionUser(session: string, now: number): SessionUser | null {
    const hash = sha256(session)
    const row = this.#db.prepare(`SELECT users.id AS id, users.email AS email, sessions.expires_at AS expiresAt
      FROM sessions JOIN users ON users.id = sessions.user_id WHERE sessions.token_sha256 = ? AND sessions.expires_at > ?`)
      .get(hash, now) as { id: number, email: string, expiresAt: number } | undefined
    if (!row) return null
    const renewed = row.expiresAt <= now + SESSION_MS - DAY_MS
    if (renewed) this.#db.prepare('UPDATE sessions SET expires_at = ? WHERE token_sha256 = ?').run(now + SESSION_MS, hash)
    return { id: row.id, email: row.email, renewed }
  }

  signOut(session: string): void {
    this.#db.prepare('DELETE FROM sessions WHERE token_sha256 = ?').run(sha256(session))
  }

  /** The account and everything it keeps: its recordings and photos, sessions, places and links not
   *  yet used. The files go first: when they cannot, the account stays, to be deleted again. All under
   *  the write lock, as a part is taken and an item kept: none of the account's comes in between. */
  deleteUser(id: number): void {
    this.#transaction(() => {
      this.media.deleteFilesOf(id)
      this.#db.prepare('DELETE FROM login_links WHERE email = (SELECT email FROM users WHERE id = ?)').run(id)
      this.#db.prepare('DELETE FROM users WHERE id = ?').run(id)
    })
  }

  #titles(id: number): PlaceTitle[] {
    const rows = this.#db.prepare('SELECT lat, lng, title, updated_at AS updatedAt, anchor_lat, anchor_lng FROM place_titles WHERE user_id = ? ORDER BY position')
      .all(id) as unknown as (PlaceTitle & { anchor_lat: number | null, anchor_lng: number | null })[]
    return rows.map(({ anchor_lat, anchor_lng, ...title }) => anchor_lat == null || anchor_lng == null ? title :
      { ...title, anchor: { lat: anchor_lat, lng: anchor_lng } })
  }

  /** The account's names, and its recent places in the history's order (a list kept under an older
   *  order reads in this one). */
  places(id: number): Places {
    const rows = this.#db.prepare('SELECT lat, lng, place, sone, lden, opened_at AS openedAt, level_lat, level_lng FROM recent_places WHERE user_id = ? ORDER BY position')
      .all(id) as unknown as (Omit<RecentPlace, 'levels'> & { sone: number | null, lden: number | null, level_lat: number | null, level_lng: number | null })[]
    const recent = rows.map(({ sone, lden, level_lat, level_lng, ...point }) => ({
      ...point, levels: readPointLevels({ lat: level_lat, lng: level_lng, sone, lden }),
    }))
    return { titles: this.#titles(id), recent: historyOrder(recent) }
  }

  #writeTitles(id: number, titles: PlaceTitle[]): void {
    this.#db.prepare('DELETE FROM place_titles WHERE user_id = ?').run(id)
    const insert = this.#db.prepare('INSERT INTO place_titles (user_id, position, lat, lng, title, updated_at, anchor_lat, anchor_lng) VALUES (?, ?, ?, ?, ?, ?, ?, ?)')
    titles.forEach((title, k) => insert.run(id, k, title.lat, title.lng, title.title, title.updatedAt,
      title.anchor?.lat ?? title.lat, title.anchor?.lng ?? title.lng))
  }

  #writeRecent(id: number, recent: RecentPlace[]): void {
    this.#db.prepare('DELETE FROM recent_places WHERE user_id = ?').run(id)
    const insert = this.#db.prepare('INSERT INTO recent_places (user_id, position, lat, lng, place, sone, lden, opened_at, level_lat, level_lng) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)')
    recent.forEach(({ lat, lng, place, openedAt, levels }, k) => insert.run(id, k, lat, lng, place,
      levels?.sone ?? null, levels?.lden ?? null, openedAt, levels?.lat ?? null, levels?.lng ?? null))
  }

  /** Older tabs send the raw click and display its nearest saved name. */
  setTitle(id: number, at: Point, title: string | null, updatedAt: number, anchor?: Point): PlaceTitle[] {
    return this.#transaction(() => {
      const before = this.#titles(id)
      const old = anchor ? undefined : nearestPlace(before, at)
      const target = old ?? at
      const owner = anchor ?? old?.anchor ?? nearestPlace(this.places(id).recent, target) ?? target
      const titles = withTitleAt(before, target, title, updatedAt, { lat: owner.lat, lng: owner.lng })
      if (titles !== before) this.#writeTitles(id, titles)
      return titles
    })
  }

  setRecent(id: number, recent: RecentPlace[]): void {
    this.#transaction(() => this.#writeRecent(id, recent))
  }

  /** A browser's places added to the account at the visitor's word: the names merged
   *  (`mergedTitles`), the recent places taken only when the account has none. */
  importPlaces(id: number, browser: Places): Places {
    return this.#transaction(() => {
      const account = this.places(id)
      const recent = account.recent.length > 0 ? account.recent : browser.recent
      const titles = mergedTitles(account.titles, bindPlaceTitles(browser.titles, browser.recent), recent)
      const places = { titles, recent }
      this.#writeTitles(id, places.titles)
      this.#writeRecent(id, places.recent)
      return places
    })
  }
}
