// A visitor's recordings and photos in the accounts' database, their files beside it
// (`<database>-media/<account id>/<item id>.wav|.jpg`). A take recorded without an account is an item
// without an owner, with its device's random id's SHA-256, its file apart
// (`<database>-anonymous/<item id>.wav`) and staying there: an account signed in on that device claims
// it by becoming its owner, and one nobody claims stays. An upload sent in parts gathers in a file of its
// own (`<database>-uploads/<item id>`) under a row that says whose it is and the room held for it, until
// its whole body is checked and kept as an item, or no part came for a day; a part, an upload's end and
// its keeping act on that row under the database's write lock, and the backups copy no upload on its
// way. A file is written before its row's: a crash leaves at most a file without a row, which a sweep
// removes.
import { createHash, randomBytes } from 'node:crypto'
import { appendFileSync, mkdirSync, readdirSync, renameSync, rmSync, statSync, statfsSync, writeFileSync } from 'node:fs'
import { basename, dirname, join } from 'node:path'
import type { DatabaseSync } from 'node:sqlite'
import { samePlace } from '../../../frontend/src/lib/place-rules.ts'
import type { MediaItem } from '../../../frontend/src/lib/media.ts'
import { MEDIA_KINDS, type MediaKind } from '../media/check.ts'
import { DAY_MS, HOUR_MS } from '../time.ts'
import { sha256, transaction } from './database.ts'

/** What one account keeps: 200 recordings and photos in 2 GiB, about 35 recordings of ten minutes
 *  or 700 of half a minute. */
export const MEDIA_ITEMS_MAX = 200
const MEDIA_BYTES_MAX = 2 * 1024 ** 3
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
interface UploadWhole { serial: number, body: string, rebuilt: string }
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

export interface MediaStoreOptions {
  diskFreeMinBytes?: number
  anonymousKeptBytesMax?: number
  /** Reads a disk's free bytes (a test fixes it: the disk it shares changes meanwhile). */
  freeBytesOf?: (path: string) => number
}

/** The directories beside the database at `path` (the items', the takes' without an account and the
 *  uploads'), made if missing, the database's own directory with them. */
export function mediaDirectories(path: string): [string, string, string] {
  const directories: [string, string, string] = [`${path}-media`, `${path}-anonymous`, `${path}-uploads`]
  for (const directory of directories) mkdirSync(directory, { recursive: true, mode: 0o700 })
  return directories
}

export class MediaStore {
  readonly #db: DatabaseSync
  readonly #media: string
  readonly #anonymous: string
  readonly #uploads: string
  readonly #diskFreeMinBytes: number
  readonly #freeBytesOf: (directory: string) => number
  readonly #anonymousKeptBytesMax: number
  #swept = 0

  /** The items of the accounts' database `db`, their files in `directories` (`mediaDirectories`). */
  constructor(db: DatabaseSync, directories: [string, string, string], { diskFreeMinBytes = DISK_FREE_MIN_BYTES,
    anonymousKeptBytesMax = ANONYMOUS_KEPT_BYTES_MAX, freeBytesOf = freeBytesOnDisk }: MediaStoreOptions = {}) {
    this.#db = db
    ;[this.#media, this.#anonymous, this.#uploads] = directories
    this.#diskFreeMinBytes = diskFreeMinBytes
    this.#freeBytesOf = freeBytesOf
    this.#anonymousKeptBytesMax = anonymousKeptBytesMax
  }

  #transaction<T>(run: () => T): T {
    return transaction(this.#db, run)
  }

  /** Forgets the receipts of takes without an account over a day old, sweeps the files without rows,
   *  and ends the uploads no part came for. */
  forgetEnded(now: number): void {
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

  /** Removes the files of account `userId`'s items and uploads, within the transaction that deletes the
   *  account. */
  deleteFilesOf(userId: number): void {
    for (const { id: item } of this.#db.prepare('SELECT id FROM media WHERE user_id = ? AND device_sha256 IS NOT NULL').all(userId) as { id: string }[]) {
      rmSync(join(this.#anonymous, item + MEDIA_KINDS.sound.extension), { force: true })
    }
    rmSync(this.#mediaDirectory(userId), { recursive: true, force: true })
    for (const { id: upload } of this.#db.prepare('SELECT id FROM uploads WHERE user_id = ?').all(userId) as { id: string }[]) {
      rmSync(this.#uploadPath(upload), { force: true })
    }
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
