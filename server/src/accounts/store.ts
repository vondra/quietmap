// The accounts in SQLite (node:sqlite): the sign-in links mailed with their codes, the sessions, each
// account's place names and recent places (frontend/src/lib/place-rules.ts), and its recordings and
// photos, whose files lie beside the database (`<database>-media/<account id>/<item id>.wav|.jpg`). A
// take recorded without an account is an item without an owner, with its device's random id's SHA-256,
// its file apart (`<database>-anonymous/<item id>.wav`) and staying there: an account signed in on that
// device claims it by becoming its owner, and one nobody claims stays. An upload sent in parts gathers
// in a file of its own (`<database>-uploads/<item id>`) under a row that says whose it is and the room
// held for it, until its whole body is checked and kept as an item, or no part came for a day; a part,
// an upload's end and its keeping act on that row under the database's write lock, and the backups copy
// no upload on its way. Tokens, and the challenge a page
// that asked for a link types its code with, are 32 random bytes, and only their SHA-256 is kept, so the
// database alone signs nobody in. A link's six-digit code, which a million tries would find from its
// SHA-256, is kept as an HMAC of its challenge's SHA-256 and itself, so that equal codes differ, under a
// key in a file of its own beside the database (`<database>-code-key`), made once and readable by the
// server's user alone. The backups copy the database and the media, not that file: a copy of them gives
// no code away, and a code outlives a restart. Every change that must not half happen is one transaction,
// and a file is written before its row's: a crash leaves at most a file without a row, which a sweep
// removes.
import { createHash, createHmac, randomBytes, randomInt, timingSafeEqual } from 'node:crypto'
import { appendFileSync, existsSync, linkSync, mkdirSync, readFileSync, readdirSync, renameSync, rmSync, statSync, statfsSync, writeFileSync } from 'node:fs'
import { basename, dirname, join } from 'node:path'
import { DatabaseSync } from 'node:sqlite'
import { bindPlaceTitles, historyOrder, mergedTitles, nearestPlace, readPointLevels, samePlace, withTitleAt, type PlaceTitle, type RecentPlace } from '../../../frontend/src/lib/place-rules.ts'
import type { Point } from '../../../frontend/src/lib/coordinates.ts'
import type { MediaItem } from '../../../frontend/src/lib/media.ts'
import { LINK_MS } from '../../../frontend/src/lib/sign-in-code.ts'
import { MEDIA_KINDS, type MediaKind } from '../media/check.ts'

/** Links mailed to one address in an hour. */
export const LINKS_AN_ADDRESS_AN_HOUR = 3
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
export const SESSION_MS = 180 * 86_400_000
/** An address that asked for a link is kept this long, to count its links. */
export const HOUR_MS = 3_600_000
const DAY_MS = 86_400_000
/** What one account keeps: 200 recordings and photos in 2 GiB, about 35 recordings of ten minutes
 *  or 700 of half a minute. */
export const MEDIA_ITEMS_MAX = 200
export const MEDIA_BYTES_MAX = 2 * 1024 ** 3
/** Takes recorded without an account received a day, counted in a ledger that claims and deletions do
 *  not shrink: one device's, and every device's with their bytes (one account's room), so that nobody
 *  fills the disk or the listening with them. */
export const ANONYMOUS_TAKES_A_DEVICE_A_DAY = 20
export const ANONYMOUS_TAKES_A_DAY = 500
export const ANONYMOUS_BYTES_A_DAY = 2 * 1024 ** 3
/** Takes nobody claimed, kept as long as they help the map (the terms), take at most this. */
const ANONYMOUS_KEPT_BYTES_MAX = 20 * 1024 ** 3
/** A file without a row, from a write cut short, is swept this long after it was written, and the sweep
 *  runs at most this often. */
const FILE_WITHOUT_ROW_MS = HOUR_MS
const SWEEP_MS = DAY_MS
/** An upload in parts no part of which came for this long is dropped: a phone asleep for a night goes
 *  on in the morning, and what a visitor discarded half sent is gone within a day. */
export const UPLOAD_NOT_CONTINUED_MS = DAY_MS
/** Uploads stop while the disk keeping them has less free: the heatmap and the builds share it. */
const DISK_FREE_MIN_BYTES = 100 * 1024 ** 3

/** The bytes free to this process on the disk holding `directory`. */
function freeBytesOnDisk(directory: string): number {
  const disk = statfsSync(directory)
  return disk.bavail * disk.bsize
}

const SCHEMA = `
CREATE TABLE IF NOT EXISTS users (id INTEGER PRIMARY KEY, email TEXT NOT NULL UNIQUE, created_at INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS login_links (token_sha256 TEXT PRIMARY KEY, email TEXT NOT NULL,
  created_at INTEGER NOT NULL, expires_at INTEGER NOT NULL, challenge_sha256 TEXT, code_hmac TEXT,
  wrong_codes INTEGER NOT NULL DEFAULT 0);
CREATE INDEX IF NOT EXISTS login_links_email ON login_links (email, created_at);
CREATE TABLE IF NOT EXISTS sessions (token_sha256 TEXT PRIMARY KEY,
  user_id INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE, expires_at INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS place_titles (user_id INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE,
  position INTEGER NOT NULL, lat REAL NOT NULL, lng REAL NOT NULL, title TEXT NOT NULL,
  updated_at INTEGER NOT NULL, anchor_lat REAL, anchor_lng REAL, PRIMARY KEY (user_id, position));
CREATE TABLE IF NOT EXISTS recent_places (user_id INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE,
  position INTEGER NOT NULL, lat REAL NOT NULL, lng REAL NOT NULL, place TEXT, sone REAL, lden REAL,
  opened_at INTEGER NOT NULL DEFAULT 0, level_lat REAL, level_lng REAL, PRIMARY KEY (user_id, position));
CREATE TABLE IF NOT EXISTS anonymous_receipts (received_at INTEGER NOT NULL, device_sha256 TEXT NOT NULL, bytes INTEGER NOT NULL, take_id TEXT);
CREATE INDEX IF NOT EXISTS anonymous_receipts_time ON anonymous_receipts (received_at);
CREATE TABLE IF NOT EXISTS uploads (serial INTEGER PRIMARY KEY AUTOINCREMENT, id TEXT NOT NULL UNIQUE,
  user_id INTEGER REFERENCES users (id) ON DELETE CASCADE, device_sha256 TEXT, body_bytes INTEGER NOT NULL, kept_bytes INTEGER NOT NULL);
`
/** The items, a take sent without an account among them with no owner and its device; an older
 *  database, whose items all had owners, is rebuilt to it (SQLite cannot drop a NOT NULL). */
const MEDIA_SCHEMA = `
CREATE TABLE media (id TEXT PRIMARY KEY, user_id INTEGER REFERENCES users (id) ON DELETE CASCADE,
  kind TEXT NOT NULL, lat REAL NOT NULL, lng REAL NOT NULL, taken_at INTEGER NOT NULL, bytes INTEGER NOT NULL,
  duration_s REAL, sha256 TEXT NOT NULL, details TEXT NOT NULL, device_sha256 TEXT, received_at INTEGER);
CREATE INDEX media_user ON media (user_id);
CREATE INDEX media_device ON media (device_sha256);
`
const MEDIA_COLUMNS = 'id, kind, lat, lng, taken_at AS takenAt, bytes, duration_s AS durationS'
/** An item's row as the store reads it: its owner (null before a claim) and its device (a take sent
 *  without an account), which says where its file lies. */
type MediaRow = MediaItem & { userId: number | null, device: string | null, sha256: string }
const MEDIA_ROW = `user_id AS userId, device_sha256 AS device, sha256, ${MEDIA_COLUMNS}`
/** An upload in parts as each of its parts says it: the page's id for the item, the account sending it
 *  or, without one, the device's random id, its body's bytes and the bytes the map will keep of it. */
export interface UploadInParts { id: string, userId: number | null, device: string | null, bodyBytes: number, keptBytes: number }
/** A refusal of a take without an account: a day's limit with when it reopens, or no room. */
export type AnonymousRefusal = { limit: 'device' | 'day', reopensAt: number } | 'kept full' | 'disk full'
/** Where an upload in parts stands: kept already as its item, begun and so many bytes in, free to begin
 *  (null), or refused: the id is another's, its lengths are not those it began with, or no room. */
export type UploadStands = MediaItem | number | null | 'taken' | 'other lengths' | 'full' | AnonymousRefusal
/** An upload with every byte in, for its finishing: its row's serial, which no later upload under its
 *  id has, where its body lies, and where a file rebuilt from it may be written. */
export interface UploadWhole { serial: number, body: string, rebuilt: string }
/** What an item keeps: bytes in memory, or a file written already, with its bytes and SHA-256. */
export type KeptFile = Buffer | { path: string, bytes: number, sha256: string }
const bytesOf = (file: KeptFile) => Buffer.isBuffer(file) ? file.length : file.bytes
const sha256Of = (file: KeptFile) => Buffer.isBuffer(file) ? createHash('sha256').update(file).digest('hex') : file.sha256
const itemOf = ({ id, kind, lat, lng, takenAt, bytes, durationS }: MediaRow): MediaItem => ({ id, kind, lat, lng, takenAt, bytes, durationS })
/** A file removed, or left for the next sweep when it cannot be: one failure stops not the sweep, which
 *  a timer runs. */
function removeQuietly(path: string) {
  try {
    rmSync(path, { force: true })
  } catch (error) {
    console.error(`could not remove ${basename(path)}: ${(error as Error).message}`)
  }
}
function statQuietly(path: string) {
  try {
    return statSync(path)
  } catch {
    return null
  }
}

const sha256 = (token: string) => createHash('sha256').update(token).digest('hex')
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
  readonly #media: string
  readonly #anonymous: string
  readonly #uploads: string
  readonly #diskFreeMinBytes: number
  readonly #freeBytesOf: (directory: string) => number
  readonly #anonymousKeptBytesMax: number
  readonly #codeKey: Buffer
  #swept = 0

  /** `freeBytesOf` reads a disk's free bytes (a test fixes it: the disk it shares changes meanwhile). */
  constructor(path: string, { diskFreeMinBytes = DISK_FREE_MIN_BYTES, anonymousKeptBytesMax = ANONYMOUS_KEPT_BYTES_MAX, freeBytesOf = freeBytesOnDisk } = {}) {
    this.#media = `${path}-media`
    this.#anonymous = `${path}-anonymous`
    this.#diskFreeMinBytes = diskFreeMinBytes
    this.#freeBytesOf = freeBytesOf
    this.#anonymousKeptBytesMax = anonymousKeptBytesMax
    mkdirSync(this.#media, { recursive: true, mode: 0o700 })
    mkdirSync(this.#anonymous, { recursive: true, mode: 0o700 })
    this.#uploads = `${path}-uploads`
    mkdirSync(this.#uploads, { recursive: true, mode: 0o700 })
    this.#codeKey = codeKey(`${path}-code-key`)
    this.#db = new DatabaseSync(path)
    // What is deleted is gone from the file at its commit (the terms delete an account and its items at
    // once): secure_delete overwrites it, where node's SQLite would leave it in free space, and a rollback
    // journal, unlike a write-ahead log, keeps no older page in the files after the commit.
    this.#db.exec('PRAGMA journal_mode = DELETE; PRAGMA secure_delete = ON; PRAGMA busy_timeout = 5000; PRAGMA foreign_keys = ON;')
    this.#db.exec(SCHEMA)
    const media = new Set(this.#db.prepare('PRAGMA table_info(media)').all().map(column => column.name))
    if (!media.has('device_sha256')) {
      this.#transaction(() => {
        if (media.size) this.#db.exec('ALTER TABLE media RENAME TO media_owned; DROP INDEX IF EXISTS media_user')
        this.#db.exec(MEDIA_SCHEMA)
        if (media.size) {
          this.#db.exec(`INSERT INTO media (id, user_id, kind, lat, lng, taken_at, bytes, duration_s, sha256, details)
            SELECT id, user_id, kind, lat, lng, taken_at, bytes, duration_s, sha256, details FROM media_owned; DROP TABLE media_owned`)
        }
      })
    }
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
    // A database from before a take's receipt named it: its receipts name none, and count as they did.
    if (!this.#db.prepare('PRAGMA table_info(anonymous_receipts)').all().some(column => column.name === 'take_id')) {
      this.#db.exec('ALTER TABLE anonymous_receipts ADD COLUMN take_id TEXT')
    }
    // A database from before the codes: its links mailed without one work by the link alone.
    const links = new Set(this.#db.prepare('PRAGMA table_info(login_links)').all().map(column => column.name))
    this.#transaction(() => {
      for (const [name, type] of [['challenge_sha256', 'TEXT'], ['code_hmac', 'TEXT'], ['wrong_codes', 'INTEGER NOT NULL DEFAULT 0']]) {
        if (!links.has(name)) this.#db.exec(`ALTER TABLE login_links ADD COLUMN ${name} ${type}`)
      }
    })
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
    this.forgetEnded(Date.now())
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
   *  link never used leaves nothing behind. */
  forgetEnded(now: number): void {
    this.#db.prepare('DELETE FROM login_links WHERE created_at <= ?').run(now - HOUR_MS)
    this.#db.prepare('DELETE FROM sessions WHERE expires_at <= ?').run(now)
    this.#db.prepare('DELETE FROM anonymous_receipts WHERE received_at <= ?').run(now - DAY_MS)
    if (now - this.#swept >= SWEEP_MS) this.#sweepFilesWithoutRows(now)
    // An upload's file says by its time when its last part came; a row or a file without the other ends.
    // Judged again under the write lock, as a part is taken: an upload a part came for meanwhile stays.
    const idle = (name: string) => now - (statQuietly(this.#uploadPath(name))?.mtimeMs ?? 0) >= UPLOAD_NOT_CONTINUED_MS
    const begun = (this.#db.prepare('SELECT id FROM uploads').all() as { id: string }[]).map(row => row.id)
    for (const name of new Set([...begun, ...readdirSync(this.#uploads)])) {
      if (idle(name)) {
        this.#transaction(() => {
          if (!idle(name)) return
          this.#db.prepare('DELETE FROM uploads WHERE id = ?').run(name)
          removeQuietly(this.#uploadPath(name))
        })
      }
    }
  }

  /** Removes the files no row names, written at least FILE_WITHOUT_ROW_MS ago: a write cut short before
   *  its row was kept. Uploads write and keep within one synchronous call, so none is caught between. */
  #sweepFilesWithoutRows(now: number): void {
    this.#swept = now
    const named = new Set((this.#db.prepare('SELECT id, user_id AS userId, device_sha256 AS device, kind FROM media').all() as unknown as MediaRow[])
      .map(row => this.#itemPath(row)))
    const directories = [this.#anonymous, ...readdirSync(this.#media).map(name => join(this.#media, name))]
    for (const directory of directories) {
      for (const name of readdirSync(directory)) {
        const path = join(directory, name)
        if (!named.has(path) && now - (statQuietly(path)?.mtimeMs ?? now) >= FILE_WITHOUT_ROW_MS) removeQuietly(path)
      }
    }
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
      for (const { id: item } of this.#db.prepare('SELECT id FROM media WHERE user_id = ? AND device_sha256 IS NOT NULL').all(id) as { id: string }[]) {
        rmSync(join(this.#anonymous, item + MEDIA_KINDS.sound.extension), { force: true })
      }
      rmSync(this.#mediaDirectory(id), { recursive: true, force: true })
      for (const { id: upload } of this.#db.prepare('SELECT id FROM uploads WHERE user_id = ?').all(id) as { id: string }[]) {
        rmSync(this.#uploadPath(upload), { force: true })
      }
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

  /** Where an item's file lies: a take sent without an account in the folder apart, for good. */
  #itemPath(item: { id: string, kind: MediaKind, userId: number | null, device: string | null }): string {
    return item.device ? join(this.#anonymous, item.id + MEDIA_KINDS.sound.extension)
      : join(this.#mediaDirectory(item.userId!), item.id + MEDIA_KINDS[item.kind].extension)
  }

  /** Keeps a new item's file and row: `decide` answers without the file (a take kept already, or a
   *  refusal), then the disk's room is judged once, the file is written beside `path`, unless it is
   *  written already, and `decide` again and `keep` run in the transaction, which renames the file there
   *  with its row: the transaction holds the metadata alone, a crash leaves at most a file without a row,
   *  and a write or keep that fails, or a file not kept, leaves no file. */
  #writeThenKeep<T>(id: string, path: string, file: KeptFile, decide: () => T | null, keep: (place: () => void) => T): T | 'disk full' {
    const part = Buffer.isBuffer(file) ? `${path}.${randomBytes(6).toString('hex')}.part` : file.path
    let placed = false
    try {
      const decided = decide()
      if (decided !== null) return decided
      mkdirSync(dirname(path), { recursive: true, mode: 0o700 })
      if (Buffer.isBuffer(file)) {
        if (!this.#diskHasRoom(dirname(path), file.length, id)) return 'disk full'
        writeFileSync(part, file, { mode: 0o600 })
      }
      return this.#transaction(() => decide() ?? keep(() => {
        renameSync(part, path)
        placed = true
      }))
    } catch (error) {
      if (placed) rmSync(path, { force: true })
      throw error
    } finally {
      rmSync(part, { force: true })
    }
  }

  /** What the account keeps and holds room for: its items, and its uploads in parts but `exceptUpload`. */
  #used(userId: number, exceptUpload = ''): { count: number, bytes: number } {
    return this.#db.prepare(`SELECT count(*) AS count, coalesce(sum(bytes), 0) AS bytes FROM (SELECT bytes FROM media WHERE user_id = ?
      UNION ALL SELECT kept_bytes FROM uploads WHERE user_id = ? AND id != ?)`).get(userId, userId, exceptUpload) as { count: number, bytes: number }
  }

  /** The account's room for one more item of `bytes`, the one its upload `id` holds room for. */
  #roomFor(userId: number, bytes: number, id: string): boolean {
    const used = this.#used(userId, id)
    return used.count < MEDIA_ITEMS_MAX && used.bytes + bytes <= MEDIA_BYTES_MAX
  }

  /** The disk's room for `bytes` more above its floor, beside the body and the kept bytes of every
   *  upload begun but `exceptUpload`, which come by and by: what is free is theirs first. */
  #diskHasRoom(directory: string, bytes: number, exceptUpload = ''): boolean {
    const held = this.#db.prepare('SELECT coalesce(sum(body_bytes + kept_bytes), 0) AS bytes FROM uploads WHERE id != ?').get(exceptUpload) as { bytes: number }
    return this.#freeBytesOf(directory) - held.bytes - bytes >= this.#diskFreeMinBytes
  }

  /** Keeps `file`, already checked, as the account's item, with `details` (JSON): the item kept under
   *  its id already when this repeats its bytes (a retry after a lost answer), 'taken' when the id holds
   *  other bytes or another's take, a take sent without an account included (only its device claims it),
   *  'full' when the account has no room, 'disk full'. Finishing the upload `whole`, it is kept only
   *  while that upload stands, else 'ended': deleted with its account, or begun anew, meanwhile. */
  addMedia(userId: number, item: Omit<MediaItem, 'bytes'>, details: string, file: KeptFile, whole?: number): MediaItem | 'taken' | 'ended' | 'full' | 'disk full' {
    const hash = sha256Of(file)
    const bytes = bytesOf(file)
    const decide = () => {
      const kept = this.#db.prepare(`SELECT ${MEDIA_ROW} FROM media WHERE id = ?`).get(item.id) as MediaRow | undefined
      if (kept) return kept.sha256 === hash && kept.userId === userId ? itemOf(kept) : 'taken'
      const begun = this.#uploadBegun(item.id)
      if (whole !== undefined && begun?.serial !== whole) return 'ended'
      if (begun && begun.userId !== userId) return 'taken'
      return this.#roomFor(userId, bytes, item.id) ? null : 'full'
    }
    return this.#writeThenKeep(item.id, this.#itemPath({ ...item, userId, device: null }), file, decide, place => {
      this.#db.prepare(`INSERT INTO media (id, user_id, kind, lat, lng, taken_at, bytes, duration_s, sha256, details)
        VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)`)
        .run(item.id, userId, item.kind, item.lat, item.lng, item.takenAt, bytes, item.durationS, hash, details)
      this.#endUploadOf(item.id)
      place()
      return { ...item, bytes }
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
    const row = this.#db.prepare(`SELECT ${MEDIA_ROW} FROM media WHERE id = ? AND user_id = ?`).get(id, userId) as MediaRow | undefined
    if (!row) return null
    const path = this.#itemPath(row)
    return { kind: row.kind, directory: dirname(path), name: basename(path) }
  }

  /** Deletes the account's item `id` with its file: false when the account has no such item. */
  deleteMedia(userId: number, id: string): boolean {
    return this.#transaction(() => {
      const row = this.#db.prepare('DELETE FROM media WHERE id = ? AND user_id = ? RETURNING id, kind, user_id AS userId, device_sha256 AS device')
        .get(id, userId) as MediaRow | undefined
      if (row) rmSync(this.#itemPath(row), { force: true })
      return row != null
    })
  }
  /** Whether the take `id` of `bytes` sent without an account from `device` may come in now, before its
   *  body is read: null when it may, as one this device has kept already, which is then answered; else
   *  the day's limit with when it reopens, 'kept full' past the bytes every unclaimed take may take, or
   *  'disk full'. The transaction that keeps it asks again. */
  admitAnonymousTake(device: string, id: string, bytes: number, now: number): AnonymousRefusal | null {
    const deviceHash = sha256(device)
    if (this.#db.prepare('SELECT 1 FROM media WHERE id = ? AND device_sha256 = ?').get(id, deviceHash)) return null
    return this.#anonymousRefusal(deviceHash, id, bytes, now) ?? (this.#diskHasRoom(this.#anonymous, bytes, id) ? null : 'disk full')
  }

  /** The day's receipt of the take `id` from the device, if it is counted already: one take is one. */
  #counted(deviceHash: string, id: string, now: number): { rowid: number, bytes: number } | undefined {
    return this.#db.prepare('SELECT rowid, bytes FROM anonymous_receipts WHERE take_id = ? AND device_sha256 = ? AND received_at > ?')
      .get(id, deviceHash, now - DAY_MS) as { rowid: number, bytes: number } | undefined
  }

  /** Why the take `id` of `bytes` may not come from the device now, or null: a take counted already,
   *  begun in parts or refused and sent again, takes no second place among the device's or the day's. */
  #anonymousRefusal(deviceHash: string, id: string, bytes: number, now: number): { limit: 'device' | 'day', reopensAt: number } | 'kept full' | null {
    const day = now - DAY_MS
    const counted = this.#counted(deviceHash, id, now)
    const fromDevice = this.#db.prepare('SELECT count(*) AS count, min(received_at) AS first FROM anonymous_receipts WHERE device_sha256 = ? AND received_at > ?')
      .get(deviceHash, day) as { count: number, first: number | null }
    if (!counted && fromDevice.count >= ANONYMOUS_TAKES_A_DEVICE_A_DAY) return { limit: 'device', reopensAt: fromDevice.first! + DAY_MS }
    const all = this.#db.prepare('SELECT count(*) AS count, coalesce(sum(bytes), 0) AS bytes, min(received_at) AS first FROM anonymous_receipts WHERE received_at > ?')
      .get(day) as { count: number, bytes: number, first: number | null }
    if ((!counted && all.count >= ANONYMOUS_TAKES_A_DAY) || all.bytes - (counted?.bytes ?? 0) + bytes > ANONYMOUS_BYTES_A_DAY) {
      return { limit: 'day', reopensAt: (all.first ?? now) + DAY_MS }
    }
    const unclaimed = this.#db.prepare(`SELECT coalesce(sum(bytes), 0) AS bytes FROM (SELECT bytes FROM media WHERE user_id IS NULL
      UNION ALL SELECT kept_bytes FROM uploads WHERE user_id IS NULL AND id != ?)`).get(id) as { bytes: number }
    return unclaimed.bytes + bytes > this.#anonymousKeptBytesMax ? 'kept full' : null
  }

  /** The take `id` of `bytes`, or the room held for it, counted in the day's ledger, once. */
  #receive(deviceHash: string, id: string, bytes: number, now: number): void {
    const counted = this.#counted(deviceHash, id, now)
    if (counted) this.#db.prepare('UPDATE anonymous_receipts SET bytes = ? WHERE rowid = ?').run(Math.max(bytes, counted.bytes), counted.rowid)
    else this.#db.prepare('INSERT INTO anonymous_receipts (received_at, device_sha256, bytes, take_id) VALUES (?, ?, ?, ?)').run(now, deviceHash, bytes, id)
  }

  /** Keeps `file`, a recording already checked, sent without an account from `device` (its random id),
   *  as an item without an owner: the take kept already when its id holds these bytes from this device,
   *  'taken' when it holds anything else (which says nothing of it); a refusal as `admitAnonymousTake`;
   *  finishing the upload `whole`, 'ended' when that upload stands no more. */
  addAnonymousTake(device: string, take: Omit<MediaItem, 'kind' | 'bytes'> & { durationS: number }, file: KeptFile, now: number, whole?: number):
    MediaItem | 'taken' | 'ended' | AnonymousRefusal {
    const hash = sha256Of(file)
    const deviceHash = sha256(device)
    const item: MediaItem = { ...take, kind: 'sound', bytes: bytesOf(file) }
    const decide = () => {
      const kept = this.#db.prepare(`SELECT ${MEDIA_ROW} FROM media WHERE id = ?`).get(take.id) as MediaRow | undefined
      if (kept) return kept.device === deviceHash && kept.sha256 === hash ? itemOf(kept) : 'taken'
      const begun = this.#uploadBegun(take.id)
      if (whole !== undefined && begun?.serial !== whole) return 'ended'
      if (begun && begun.device !== deviceHash) return 'taken'
      return this.#anonymousRefusal(deviceHash, take.id, item.bytes, now)
    }
    return this.#writeThenKeep(take.id, this.#itemPath({ ...item, userId: null, device: deviceHash }), file, decide, place => {
      this.#db.prepare(`INSERT INTO media (id, user_id, kind, lat, lng, taken_at, bytes, duration_s, sha256, details, device_sha256, received_at)
        VALUES (?, NULL, 'sound', ?, ?, ?, ?, ?, ?, '{}', ?, ?)`)
        .run(take.id, take.lat, take.lng, take.takenAt, item.bytes, take.durationS, hash, deviceHash, now)
      this.#receive(deviceHash, take.id, item.bytes, now)
      this.#endUploadOf(take.id)
      place()
      return item
    })
  }

  #uploadPath(id: string): string {
    return join(this.#uploads, id)
  }

  #uploadBegun(id: string): { serial: number, userId: number | null, device: string | null, bodyBytes: number, keptBytes: number } | undefined {
    return this.#db.prepare('SELECT serial, user_id AS userId, device_sha256 AS device, body_bytes AS bodyBytes, kept_bytes AS keptBytes FROM uploads WHERE id = ?')
      .get(id) as { serial: number, userId: number | null, device: string | null, bodyBytes: number, keptBytes: number } | undefined
  }

  /** The upload under `id` gone with what came of it, within the transaction that keeps or ends it. */
  #endUploadOf(id: string): void {
    this.#db.prepare('DELETE FROM uploads WHERE id = ?').run(id)
    removeQuietly(this.#uploadPath(id))
  }

  /** Where `upload` stands, asked before a part's body is read; one free to begin has its account's
   *  room, or a take without an account's admission, for the bytes kept of it, and the disk's for its
   *  body and what is kept of it, which lie there together while it is kept. */
  uploadStands(upload: UploadInParts, now: number): UploadStands {
    const deviceHash = upload.device === null ? null : sha256(upload.device)
    const kept = this.#db.prepare(`SELECT ${MEDIA_ROW} FROM media WHERE id = ?`).get(upload.id) as MediaRow | undefined
    if (kept) return (deviceHash === null ? kept.userId === upload.userId : kept.device === deviceHash) ? itemOf(kept) : 'taken'
    const begun = this.#uploadBegun(upload.id)
    if (begun) {
      if (begun.userId !== upload.userId || begun.device !== deviceHash) return 'taken'
      if (begun.bodyBytes !== upload.bodyBytes || begun.keptBytes !== upload.keptBytes) return 'other lengths'
      return statQuietly(this.#uploadPath(upload.id))?.size ?? 0
    }
    const refusal = deviceHash === null ? (this.#roomFor(upload.userId!, upload.keptBytes, upload.id) ? null : 'full')
      : this.#anonymousRefusal(deviceHash, upload.id, upload.keptBytes, now)
    return refusal ?? (this.#diskHasRoom(this.#uploads, upload.bodyBytes + upload.keptBytes) ? null : 'disk full')
  }

  /** Takes `part` of `upload` at `offset`; an empty part at its start begins an upload free to begin:
   *  its room held, and a take without an account counted in the day's ledger, from then. Where it
   *  stands (`uploadStands`, its start when it has not begun) when that is not at `offset`; else its
   *  bytes after the part, or, once they are all in and the disk has room for what is kept of it, the
   *  whole upload, for the caller to read, check and keep (`addMedia`, `addAnonymousTake`) or end
   *  (`endUpload`) outside this lock. The bytes go in under the database's write lock, so that two
   *  servers on one database take a part once. */
  addUploadPart(upload: UploadInParts, offset: number, part: Buffer, now: number): Exclude<UploadStands, null> | UploadWhole {
    const path = this.#uploadPath(upload.id)
    return this.#transaction(() => {
      let stands = this.uploadStands(upload, now)
      if (stands === null) {
        if (offset + part.length > 0) return 0
        writeFileSync(path, '', { mode: 0o600 })
        this.#db.prepare('INSERT INTO uploads (id, user_id, device_sha256, body_bytes, kept_bytes) VALUES (?, ?, ?, ?, ?)')
          .run(upload.id, upload.userId, upload.device === null ? null : sha256(upload.device), upload.bodyBytes, upload.keptBytes)
        if (upload.device !== null) this.#receive(sha256(upload.device), upload.id, upload.keptBytes, now)
        stands = 0
      }
      if (stands !== offset || offset + part.length > upload.bodyBytes) return stands
      if (part.length > 0) appendFileSync(path, part, { mode: 0o600 })
      if (offset + part.length < upload.bodyBytes) return offset + part.length
      if (!this.#diskHasRoom(this.#uploads, upload.keptBytes, upload.id)) return 'disk full'
      return { serial: this.#uploadBegun(upload.id)!.serial, body: path, rebuilt: `${path}.${randomBytes(6).toString('hex')}.rebuilt` }
    })
  }

  /** Ends the upload of the row `serial` with what came of it, its body refused: no later upload under
   *  its id. */
  endUpload(serial: number): void {
    this.#transaction(() => {
      const ended = this.#db.prepare('SELECT id FROM uploads WHERE serial = ?').get(serial) as { id: string } | undefined
      if (ended) this.#endUploadOf(ended.id)
    })
  }

  /** The account becomes the owner of the takes `device` sent without an account, those its room takes,
   *  their files staying where they are: how many it took and how many are left. */
  claimAnonymousTakes(userId: number, device: string): { claimed: number, left: number } {
    return this.#transaction(() => {
      const takes = this.#db.prepare('SELECT id, bytes FROM media WHERE device_sha256 = ? AND user_id IS NULL ORDER BY taken_at')
        .all(sha256(device)) as { id: string, bytes: number }[]
      const used = this.#used(userId)
      const own = this.#db.prepare('UPDATE media SET user_id = ? WHERE id = ?')
      let claimed = 0
      for (const take of takes) {
        if (used.count >= MEDIA_ITEMS_MAX) break
        if (used.bytes + take.bytes > MEDIA_BYTES_MAX) continue
        own.run(userId, take.id)
        used.count++
        used.bytes += take.bytes
        claimed++
      }
      return { claimed, left: takes.length - claimed }
    })
  }
}
