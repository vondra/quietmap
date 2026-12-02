// The recordings and photos not yet kept by their account, kept in the browser's IndexedDB from the
// moment they are made until the server keeps them or the visitor discards them, so that a reload, a
// closed tab or a phone that discards the page loses none (media-keeper.ts restores and sends them).
// Each is stored once, its bytes as the Blob itself. Without IndexedDB (some private windows), or
// without room in it, they live in the page alone.
import type { Upload } from './media.ts'

const DATABASE = 'quietmap-media'
const UPLOADS = 'uploads'

let database: Promise<IDBDatabase | null> | null = null

function openDatabase(): Promise<IDBDatabase | null> {
  database ??= new Promise(resolve => {
    try {
      const request = indexedDB.open(DATABASE, 1)
      request.onupgradeneeded = () => request.result.createObjectStore(UPLOADS, { keyPath: 'id' })
      request.onsuccess = () => resolve(request.result)
      request.onerror = () => resolve(null)
    } catch {
      resolve(null)
    }
  })
  return database
}

/** `act` on the uploads in a transaction of its own: its request's result once the transaction is
 *  done, null when the browser could not. Transactions run in the order they are asked for. */
async function inUploads<T>(mode: IDBTransactionMode, act: (uploads: IDBObjectStore) => IDBRequest<T>): Promise<T | null> {
  const db = await openDatabase()
  if (!db) return null
  return new Promise(resolve => {
    try {
      const transaction = db.transaction(UPLOADS, mode)
      const request = act(transaction.objectStore(UPLOADS))
      transaction.oncomplete = () => resolve(request.result)
      transaction.onerror = transaction.onabort = () => resolve(null)
    } catch {
      resolve(null)
    }
  })
}

export const storePendingUpload = (upload: Upload) => inUploads('readwrite', uploads => uploads.put(upload))

export const forgetPendingUpload = (id: string) => inUploads('readwrite', uploads => uploads.delete(id))

/** Every upload stored and not yet forgotten, of every account. */
export const storedPendingUploads = async (): Promise<Upload[]> => (await inUploads('readonly', uploads => uploads.getAll() as IDBRequest<Upload[]>)) ?? []
