// The accounts in SQLite (node:sqlite): the sign-in links mailed, the sessions, each account's place
// names and recent places (frontend/src/lib/place-rules.ts), and its recordings and photos, whose
// files lie beside the database (`<database>-media/<account id>/<item id>.wav|.jpg`); and apart, the
// takes recorded without an account (`<database>-anonymous/<item id>.wav`), each with its device's
// random id's SHA-256, until an account signed in on that device claims them. Tokens are 32 random
// bytes and only their SHA-256 is kept, so the database alone signs nobody in. Every change that must
// not half happen is one transaction.
import { createHash, randomBytes } from 'node:crypto'
import { mkdirSync, renameSync, rmSync, statfsSync, writeFileSync } from 'node:fs'
import { join } from 'node:path'
import { DatabaseSync } from 'node:sqlite'
import { bindPlaceTitles, historyOrder, mergedTitles, nearestPlace, readPointLevels, samePlace, withTitleAt, type PlaceTitle, type RecentPlace } from '../../../frontend/src/lib/place-rules.ts'
import type { Point } from '../../../frontend/src/lib/coordinates.ts'
import type { MediaItem } from '../../../frontend/src/lib/media.ts'
import { MEDIA_KINDS, type MediaKind } from '../media/check.ts'

/** A link works this long after it is mailed. */
export const LINK_MS = 15 * 60_000
/** Links mailed to one address in an hour. */
export const LINKS_AN_ADDRESS_AN_HOUR = 3
/** A session lasts this long after the day it was last used. */
export const SESSION_MS = 180 * 86_400_000
/** An address that asked for a link is kept this long, to count its links. */
export const HOUR_MS = 3_600_000
const DAY_MS = 86_400_000
/** What one account keeps: 200 recordings and photos in 2 GiB, about 35 recordings of ten minutes
 *  or 700 of half a minute. */
export const MEDIA_ITEMS_MAX = 200
export const MEDIA_BYTES_MAX = 2 * 1024 ** 3
/** Takes recorded without an account a day: one device's, and every device's with their bytes (one
 *  account's room), so that nobody fills the disk or the listening with them. */
export const ANONYMOUS_TAKES_A_DEVICE_A_DAY = 20
export const ANONYMOUS_TAKES_A_DAY = 500
export const ANONYMOUS_BYTES_A_DAY = 2 * 1024 ** 3
/** Uploads stop while the disk keeping them has less free: the heatmap and the builds share it. */
const DISK_FREE_MIN_BYTES = 100 * 1024 ** 3

const SCHEMA = `
CREATE TABLE IF NOT EXISTS users (id INTEGER PRIMARY KEY, email TEXT NOT NULL UNIQUE, created_at INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS login_links (token_sha256 TEXT PRIMARY KEY, email TEXT NOT NULL,
  created_at INTEGER NOT NULL, expires_at INTEGER NOT NULL);
CREATE INDEX IF NOT EXISTS login_links_email ON login_links (email, created_at);
CREATE TABLE IF NOT EXISTS sessions (token_sha256 TEXT PRIMARY KEY,
  user_id INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE, expires_at INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS place_titles (user_id INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE,
  position INTEGER NOT NULL, lat REAL NOT NULL, lng REAL NOT NULL, title TEXT NOT NULL,
  updated_at INTEGER NOT NULL, anchor_lat REAL, anchor_lng REAL, PRIMARY KEY (user_id, position));
CREATE TABLE IF NOT EXISTS recent_places (user_id INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE,
  position INTEGER NOT NULL, lat REAL NOT NULL, lng REAL NOT NULL, place TEXT, sone REAL, lden REAL,
  opened_at INTEGER NOT NULL DEFAULT 0, level_lat REAL, level_lng REAL, PRIMARY KEY (user_id, position));
CREATE TABLE IF NOT EXISTS media (id TEXT PRIMARY KEY, user_id INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE,
  kind TEXT NOT NULL, lat REAL NOT NULL, lng REAL NOT NULL, taken_at INTEGER NOT NULL, bytes INTEGER NOT NULL,
  duration_s REAL, sha256 TEXT NOT NULL, details TEXT NOT NULL);
CREATE INDEX IF NOT EXISTS media_user ON media (user_id);
CREATE TABLE IF NOT EXISTS anonymous_takes (id TEXT PRIMARY KEY, device_sha256 TEXT NOT NULL, lat REAL NOT NULL,
  lng REAL NOT NULL, taken_at INTEGER NOT NULL, received_at INTEGER NOT NULL, bytes INTEGER NOT NULL,
  duration_s REAL NOT NULL, sha256 TEXT NOT NULL);
CREATE INDEX IF NOT EXISTS anonymous_takes_device ON anonymous_takes (device_sha256, received_at);
CREATE INDEX IF NOT EXISTS anonymous_takes_received ON anonymous_takes (received_at);
`
const MEDIA_COLUMNS = 'id, kind, lat, lng, taken_at AS takenAt, bytes, duration_s AS durationS'

const sha256 = (token: string) => createHash('sha256').update(token).digest('hex')
const newToken = () => randomBytes(32).toString('base64url')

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
  readonly #media: string
  readonly #anonymous: string
  readonly #diskFreeMinBytes: number

  constructor(path: string, { diskFreeMinBytes = DISK_FREE_MIN_BYTES } = {}) {
    this.#media = `${path}-media`
    this.#anonymous = `${path}-anonymous`
    this.#diskFreeMinBytes = diskFreeMinBytes
    mkdirSync(this.#media, { recursive: true, mode: 0o700 })
    mkdirSync(this.#anonymous, { recursive: true, mode: 0o700 })
    this.#db = new DatabaseSync(path)
    // What is deleted is gone from the file at its commit (the terms delete an account and its items at
    // once): secure_delete overwrites it, where node's SQLite would leave it in free space, and a rollback
    // journal, unlike a write-ahead log, keeps no older page in the files after the commit.
    this.#db.exec('PRAGMA journal_mode = DELETE; PRAGMA secure_delete = ON; PRAGMA busy_timeout = 5000; PRAGMA foreign_keys = ON;')
    this.#db.exec(SCHEMA)
    // A database from before the recent places had times reads each opened at no known time; one from
    // when they were counted (until 2026-10-30) loses the count. In one transaction: a start cut short
    // changes both or neither.
    const columns = new Set(this.#db.prepare('PRAGMA table_info(recent_places)').all().map(column => column.name))
    if (!columns.has('opened_at') || columns.has('count') || !columns.has('level_lat')) {
      this.#transaction(() => {
        if (!columns.has('opened_at')) this.#db.exec('ALTER TABLE recent_places ADD COLUMN opened_at INTEGER NOT NULL DEFAULT 0')
        if (columns.has('count')) this.#db.exec('ALTER TABLE recent_places DROP COLUMN count')
        if (!columns.has('level_lat')) {
          this.#db.exec('ALTER TABLE recent_places ADD COLUMN level_lat REAL; ALTER TABLE recent_places ADD COLUMN level_lng REAL')
        }
      })
    }
    this.#transaction(() => {
      if (!this.#db.prepare('PRAGMA table_info(place_titles)').all().some(column => column.name === 'anchor_lat')) {
        this.#db.exec('ALTER TABLE place_titles ADD COLUMN anchor_lat REAL; ALTER TABLE place_titles ADD COLUMN anchor_lng REAL')
      }
      // A rollback to an older server can also leave new names without anchors.
      for (const row of this.#db.prepare('SELECT DISTINCT user_id FROM place_titles WHERE anchor_lat IS NULL').all()) {
        const id = Number(row.user_id)
        const { titles, recent } = this.places(id)
        this.#writeTitles(id, bindPlaceTitles(titles, recent))
      }
    })
  }

  close(): void {
    this.#db.close()
  }

  /** `run` in one transaction, rolled back if it throws. */
  #transaction<T>(run: () => T): T {
    this.#db.exec('BEGIN IMMEDIATE')
    try {
      const result = run()
      this.#db.exec('COMMIT')
      return result
    } catch (error) {
      this.#db.exec('ROLLBACK')
      throw error
    }
  }

  /** A new link's token for `email`, or null when the address had its links this hour. */
  requestLink(email: string, now: number): string | null {
    return this.#transaction(() => {
      const { count } = this.#db.prepare('SELECT count(*) AS count FROM login_links WHERE email = ? AND created_at > ?')
        .get(email, now - HOUR_MS) as { count: number }
      if (count >= LINKS_AN_ADDRESS_AN_HOUR) return null
      const token = newToken()
      this.#db.prepare('INSERT INTO login_links (token_sha256, email, created_at, expires_at) VALUES (?, ?, ?, ?)')
        .run(sha256(token), email, now, now + LINK_MS)
      return token
    })
  }

  /** A link whose mail could not be sent: it neither works nor counts. */
  forgetLink(token: string): void {
    this.#db.prepare('DELETE FROM login_links WHERE token_sha256 = ?').run(sha256(token))
  }

  /** Forgets the addresses that asked for a link over an hour ago and the sessions that ended: a
   *  link never used leaves nothing behind. */
  forgetEnded(now: number): void {
    this.#db.prepare('DELETE FROM login_links WHERE created_at <= ?').run(now - HOUR_MS)
    this.#db.prepare('DELETE FROM sessions WHERE expires_at <= ?').run(now)
  }

  /** The address a link signs in, while it works. */
  linkEmail(token: string, now: number): string | null {
    const row = this.#db.prepare('SELECT email FROM login_links WHERE token_sha256 = ? AND expires_at > ?')
      .get(sha256(token), now) as { email: string } | undefined
    return row?.email ?? null
  }

  /** Uses a link once: a new session's token for its address's account, made at its first link, or
   *  null. A token that names no link takes no write lock. */
  useLink(token: string, now: number): string | null {
    if (this.linkEmail(token, now) == null) return null
    return this.#transaction(() => {
      const row = this.#db.prepare('DELETE FROM login_links WHERE token_sha256 = ? AND expires_at > ? RETURNING email')
        .get(sha256(token), now) as { email: string } | undefined
      if (!row) return null
      this.#db.prepare('INSERT INTO users (email, created_at) VALUES (?, ?) ON CONFLICT (email) DO NOTHING').run(row.email, now)
      const { id } = this.#db.prepare('SELECT id FROM users WHERE email = ?').get(row.email) as { id: number }
      const session = newToken()
      this.#db.prepare('INSERT INTO sessions (token_sha256, user_id, expires_at) VALUES (?, ?, ?)')
        .run(sha256(session), id, now + SESSION_MS)
      return session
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
   *  yet used. The files go first: when they cannot, the account stays, to be deleted again. */
  deleteUser(id: number): void {
    rmSync(this.#mediaDirectory(id), { recursive: true, force: true })
    this.#transaction(() => {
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

  #mediaDirectory(userId: number): string {
    return join(this.#media, String(userId))
  }

  #mediaPath(userId: number, item: { id: string, kind: MediaKind }): string {
    return join(this.#mediaDirectory(userId), item.id + MEDIA_KINDS[item.kind].extension)
  }

  /** Keeps `file`, already checked, as the account's item, with `details` (JSON): the item kept under
   *  its id already when this repeats its bytes (a retry after a lost answer), 'taken' when the id
   *  holds other bytes, 'full' when the account has no room, 'disk full'. The file is written within
   *  the transaction, all of it synchronous: a row never names a missing file, and an account's
   *  deletion never runs in between. */
  addMedia(userId: number, item: Omit<MediaItem, 'bytes'>, details: string, file: Buffer): MediaItem | 'taken' | 'full' | 'disk full' {
    const hash = createHash('sha256').update(file).digest('hex')
    return this.#transaction(() => {
      const kept = this.#db.prepare(`SELECT user_id AS userId, sha256, ${MEDIA_COLUMNS} FROM media WHERE id = ?`)
        .get(item.id) as (MediaItem & { userId: number, sha256: string }) | undefined
      if (kept) {
        const { userId: owner, sha256, ...keptItem } = kept
        return owner === userId && sha256 === hash ? keptItem : 'taken'
      }
      const used = this.#db.prepare('SELECT count(*) AS count, coalesce(sum(bytes), 0) AS bytes FROM media WHERE user_id = ?')
        .get(userId) as { count: number, bytes: number }
      if (used.count >= MEDIA_ITEMS_MAX || used.bytes + file.length > MEDIA_BYTES_MAX) return 'full'
      const disk = statfsSync(this.#media)
      if (disk.bavail * disk.bsize - file.length < this.#diskFreeMinBytes) return 'disk full'
      this.#db.prepare(`INSERT INTO media (id, user_id, kind, lat, lng, taken_at, bytes, duration_s, sha256, details)
        VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)`)
        .run(item.id, userId, item.kind, item.lat, item.lng, item.takenAt, file.length, item.durationS, hash, details)
      mkdirSync(this.#mediaDirectory(userId), { recursive: true, mode: 0o700 })
      const path = this.#mediaPath(userId, item)
      try {
        writeFileSync(path, file, { mode: 0o600 })
      } catch (error) {
        rmSync(path, { force: true })
        throw error
      }
      return { ...item, bytes: file.length }
    })
  }

  /** The account's items within 30 m of `at` (`samePlace`), the latest first. */
  mediaNear(userId: number, at: { lat: number, lng: number }): MediaItem[] {
    const items = this.#db.prepare(`SELECT ${MEDIA_COLUMNS} FROM media WHERE user_id = ? ORDER BY taken_at DESC`)
      .all(userId) as unknown as MediaItem[]
    return items.filter(item => samePlace(item, at))
  }

  /** The account's item `id` and where its file is, or null. */
  mediaFile(userId: number, id: string): { kind: MediaKind, directory: string, name: string } | null {
    const row = this.#db.prepare('SELECT kind FROM media WHERE id = ? AND user_id = ?').get(id, userId) as { kind: MediaKind } | undefined
    return row ? { kind: row.kind, directory: this.#mediaDirectory(userId), name: id + MEDIA_KINDS[row.kind].extension } : null
  }

  /** Deletes the account's item `id` with its file: false when the account has no such item. */
  deleteMedia(userId: number, id: string): boolean {
    return this.#transaction(() => {
      const row = this.#db.prepare('DELETE FROM media WHERE id = ? AND user_id = ? RETURNING kind').get(id, userId) as { kind: MediaKind } | undefined
      if (row) rmSync(this.#mediaPath(userId, { id, kind: row.kind }), { force: true })
      return row != null
    })
  }
  /** Keeps `file`, a recording already checked, sent without an account from `device` (its random id),
   *  apart from every account's items: the take kept already when this repeats its bytes from that
   *  device, 'taken' when its id holds another, 'device' when the device sent its takes of the day,
   *  'day' when every device's are in, 'disk full'. */
  addAnonymousTake(device: string, take: Omit<MediaItem, 'kind' | 'bytes'> & { durationS: number }, file: Buffer, now: number):
    MediaItem | 'taken' | 'device' | 'day' | 'disk full' {
    const hash = createHash('sha256').update(file).digest('hex')
    const deviceHash = sha256(device)
    const item: MediaItem = { ...take, kind: 'sound', bytes: file.length }
    return this.#transaction(() => {
      const kept = this.#db.prepare('SELECT device_sha256 AS device, sha256 FROM anonymous_takes WHERE id = ? UNION ALL SELECT NULL, sha256 FROM media WHERE id = ?')
        .get(take.id, take.id) as { device: string | null, sha256: string } | undefined
      if (kept) return kept.device === deviceHash && kept.sha256 === hash ? item : 'taken'
      const day = now - DAY_MS
      const fromDevice = this.#db.prepare('SELECT count(*) AS count FROM anonymous_takes WHERE device_sha256 = ? AND received_at > ?')
        .get(deviceHash, day) as { count: number }
      if (fromDevice.count >= ANONYMOUS_TAKES_A_DEVICE_A_DAY) return 'device'
      const all = this.#db.prepare('SELECT count(*) AS count, coalesce(sum(bytes), 0) AS bytes FROM anonymous_takes WHERE received_at > ?')
        .get(day) as { count: number, bytes: number }
      if (all.count >= ANONYMOUS_TAKES_A_DAY || all.bytes + file.length > ANONYMOUS_BYTES_A_DAY) return 'day'
      const disk = statfsSync(this.#anonymous)
      if (disk.bavail * disk.bsize - file.length < this.#diskFreeMinBytes) return 'disk full'
      this.#db.prepare(`INSERT INTO anonymous_takes (id, device_sha256, lat, lng, taken_at, received_at, bytes, duration_s, sha256)
        VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)`)
        .run(take.id, deviceHash, take.lat, take.lng, take.takenAt, now, file.length, take.durationS, hash)
      const path = join(this.#anonymous, take.id + MEDIA_KINDS.sound.extension)
      try {
        writeFileSync(path, file, { mode: 0o600 })
      } catch (error) {
        rmSync(path, { force: true })
        throw error
      }
      return item
    })
  }

  /** The takes `device` sent without an account become the account's items, as many as its room takes,
   *  their files moved beside its own: how many did. */
  claimAnonymousTakes(userId: number, device: string): number {
    return this.#transaction(() => {
      const takes = this.#db.prepare(`SELECT id, lat, lng, taken_at AS takenAt, bytes, duration_s AS durationS, sha256
        FROM anonymous_takes WHERE device_sha256 = ? ORDER BY taken_at`).all(sha256(device)) as unknown as (MediaItem & { sha256: string })[]
      const used = this.#db.prepare('SELECT count(*) AS count, coalesce(sum(bytes), 0) AS bytes FROM media WHERE user_id = ?')
        .get(userId) as { count: number, bytes: number }
      const moved: [string, string][] = []
      try {
        for (const take of takes) {
          if (used.count >= MEDIA_ITEMS_MAX || used.bytes + take.bytes > MEDIA_BYTES_MAX) break
          this.#db.prepare(`INSERT INTO media (id, user_id, kind, lat, lng, taken_at, bytes, duration_s, sha256, details)
            VALUES (?, ?, 'sound', ?, ?, ?, ?, ?, ?, '{}')`)
            .run(take.id, userId, take.lat, take.lng, take.takenAt, take.bytes, take.durationS, take.sha256)
          this.#db.prepare('DELETE FROM anonymous_takes WHERE id = ?').run(take.id)
          mkdirSync(this.#mediaDirectory(userId), { recursive: true, mode: 0o700 })
          const from = join(this.#anonymous, take.id + MEDIA_KINDS.sound.extension)
          const to = this.#mediaPath(userId, { id: take.id, kind: 'sound' })
          renameSync(from, to)
          moved.push([from, to])
          used.count++
          used.bytes += take.bytes
        }
      } catch (error) {
        // The rows roll back: the files they named go back too.
        for (const [from, to] of moved) renameSync(to, from)
        throw error
      }
      return moved.length
    })
  }
}
