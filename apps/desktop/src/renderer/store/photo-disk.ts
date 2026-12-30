// Where the Mac keeps profile photos and whose they are, so they show offline: IndexedDB, keyed by account, computer
// and name. Every call is a no-op where there is no IndexedDB. The web never writes here (see `room-faces`).

const DB = 'kith-photos'
const STORE = 'kv'
type Key = [account: string, computer: string, name: string]

let opening: Promise<IDBDatabase> | null = null

function db(): Promise<IDBDatabase> {
  return (opening ??= new Promise<IDBDatabase>((resolve, reject) => {
    const req = indexedDB.open(DB, 1)
    req.onupgradeneeded = () => void req.result.createObjectStore(STORE)
    req.onsuccess = () => resolve(req.result)
    req.onerror = () => reject(req.error)
  }).catch((e) => {
    opening = null
    throw e
  }))
}

async function run<T>(mode: IDBTransactionMode, work: (store: IDBObjectStore) => IDBRequest<T>): Promise<T | undefined> {
  if (typeof indexedDB === 'undefined') return undefined
  const tx = (await db()).transaction(STORE, mode)
  return new Promise((resolve, reject) => {
    const req = work(tx.objectStore(STORE))
    tx.oncomplete = () => resolve(req.result)
    tx.onerror = () => reject(tx.error)
    tx.onabort = () => reject(tx.error)
  })
}

const keys = async () => ((await run('readonly', (s) => s.getAllKeys())) ?? []) as Key[]

/** One account's corner for one computer. */
export function photoDisk(account: string, computer: string) {
  const at = (name: string): Key => [account, computer, name]
  return {
    get: async (hash: string) => (await run<Uint8Array | undefined>('readonly', (s) => s.get(at(hash)))) ?? null,
    put: async (hash: string, bytes: Uint8Array) => void (await run('readwrite', (s) => s.put(bytes, at(hash)))),
    remove: async (hash: string) => void (await run('readwrite', (s) => s.delete(at(hash)))),
    hashes: async () => (await keys()).filter((k) => k[0] === account && k[1] === computer && k[2] !== 'index').map((k) => k[2]),
    index: async <T>() => (await run<T | undefined>('readonly', (s) => s.get(at('index')))) ?? null,
    setIndex: async (index: unknown) => void (await run('readwrite', (s) => s.put(index, at('index')))),
  }
}

/** Deletes everything kept under an account or computer that `gone` picks: a sign-out, a computer left or removed. */
export async function dropPhotos(gone: (account: string, computer: string) => boolean): Promise<void> {
  try {
    for (const k of await keys()) if (gone(k[0], k[1])) await run('readwrite', (s) => s.delete(k))
  } catch {
    // A disk that can't be read holds nothing that can be shown either.
  }
}
