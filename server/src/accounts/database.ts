// The accounts' SQLite file opened: its pragmas, its tables, and every older schema migrated to them,
// each step in one transaction, so that a start cut short changes all of a step or nothing. Also the
// two primitives every part of the accounts shares.
import { createHash } from 'node:crypto'
import { DatabaseSync } from 'node:sqlite'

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

/** `run` in one transaction, rolled back if it throws. */
export function transaction<T>(db: DatabaseSync, run: () => T): T {
  db.exec('BEGIN IMMEDIATE')
  try {
    const result = run()
    db.exec('COMMIT')
    return result
  } catch (error) {
    db.exec('ROLLBACK')
    throw error
  }
}

/** The SHA-256 a secret, a code's challenge or a device's id is kept as, in hex. */
export const sha256 = (text: string) => createHash('sha256').update(text).digest('hex')

/** The columns of a table, as the file has them. */
const columnsOf = (db: DatabaseSync, table: string) =>
  new Set(db.prepare(`PRAGMA table_info(${table})`).all().map(column => column.name))

/** Opens the accounts' file at `path`, migrated. */
export function openAccountsDatabase(path: string): DatabaseSync {
  const db = new DatabaseSync(path)
  // What is deleted is gone from the file at its commit (the terms delete an account and its items at
  // once): secure_delete overwrites it, where node's SQLite would leave it in free space, and a rollback
  // journal, unlike a write-ahead log, keeps no older page in the files after the commit.
  db.exec('PRAGMA journal_mode = DELETE; PRAGMA secure_delete = ON; PRAGMA busy_timeout = 5000; PRAGMA foreign_keys = ON;')
  db.exec(SCHEMA)
  const media = columnsOf(db, 'media')
  if (!media.has('device_sha256')) {
    transaction(db, () => {
      if (media.size) db.exec('ALTER TABLE media RENAME TO media_owned; DROP INDEX IF EXISTS media_user')
      db.exec(MEDIA_SCHEMA)
      if (media.size) {
        db.exec(`INSERT INTO media (id, user_id, kind, lat, lng, taken_at, bytes, duration_s, sha256, details)
          SELECT id, user_id, kind, lat, lng, taken_at, bytes, duration_s, sha256, details FROM media_owned; DROP TABLE media_owned`)
      }
    })
  }
  // A database from before the recent places had times reads each opened at no known time; one from
  // when they were counted (until 2026-10-30) loses the count.
  const columns = columnsOf(db, 'recent_places')
  if (!columns.has('opened_at') || columns.has('count') || !columns.has('level_lat')) {
    transaction(db, () => {
      if (!columns.has('opened_at')) db.exec('ALTER TABLE recent_places ADD COLUMN opened_at INTEGER NOT NULL DEFAULT 0')
      if (columns.has('count')) db.exec('ALTER TABLE recent_places DROP COLUMN count')
      if (!columns.has('level_lat')) {
        db.exec('ALTER TABLE recent_places ADD COLUMN level_lat REAL; ALTER TABLE recent_places ADD COLUMN level_lng REAL')
      }
    })
  }
  // A database from before a take's receipt named it: its receipts name none, and count as they did.
  if (!columnsOf(db, 'anonymous_receipts').has('take_id')) db.exec('ALTER TABLE anonymous_receipts ADD COLUMN take_id TEXT')
  // A database from before the codes: its links mailed without one work by the link alone.
  const links = columnsOf(db, 'login_links')
  transaction(db, () => {
    for (const [name, type] of [['challenge_sha256', 'TEXT'], ['code_hmac', 'TEXT'], ['wrong_codes', 'INTEGER NOT NULL DEFAULT 0']]) {
      if (!links.has(name)) db.exec(`ALTER TABLE login_links ADD COLUMN ${name} ${type}`)
    }
  })
  // A database from before the names had anchors: AccountStore binds its names to them.
  transaction(db, () => {
    if (!columnsOf(db, 'place_titles').has('anchor_lat')) {
      db.exec('ALTER TABLE place_titles ADD COLUMN anchor_lat REAL; ALTER TABLE place_titles ADD COLUMN anchor_lng REAL')
    }
  })
  return db
}
