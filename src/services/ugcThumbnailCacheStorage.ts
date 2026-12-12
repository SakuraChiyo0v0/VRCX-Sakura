const STORE = 'thumbnails';
const MAX_BYTES = 64 * 1024 * 1024;
const MAX_ENTRIES = 512;

export type CachedUgcThumbnail = {
    key: string;
    source: string;
    image: Blob;
    validatedAt: number;
    etag: string | null;
    lastModified: string | null;
    noCache: boolean;
};

let database: Promise<IDBDatabase> | undefined;

function openDatabase() {
    database ??= new Promise((resolve, reject) => {
        const request = indexedDB.open('vrcx-ugc-thumbnails', 1);
        request.onupgradeneeded = () => {
            request.result
                .createObjectStore(STORE, { keyPath: 'key' })
                .createIndex('validatedAt', 'validatedAt');
        };
        request.onsuccess = () => resolve(request.result);
        request.onerror = () => reject(request.error);
        request.onblocked = () =>
            reject(new Error('Thumbnail cache is blocked.'));
    });
    return database;
}

export async function readUgcThumbnail(key: string) {
    const db = await openDatabase();
    return new Promise<CachedUgcThumbnail | undefined>((resolve, reject) => {
        const request = db.transaction(STORE).objectStore(STORE).get(key);
        request.onsuccess = () => resolve(request.result);
        request.onerror = () => reject(request.error);
    });
}

export async function deleteUgcThumbnailGroup(prefix: string) {
    const db = await openDatabase();
    return new Promise<void>((resolve, reject) => {
        const transaction = db.transaction(STORE, 'readwrite');
        transaction.oncomplete = () => resolve();
        transaction.onabort = () => reject(transaction.error);
        transaction
            .objectStore(STORE)
            .delete(IDBKeyRange.bound(prefix, `${prefix}\uffff`));
    });
}

export async function writeUgcThumbnail(
    key: string,
    value?: CachedUgcThumbnail,
    removeOnlySource?: string
) {
    const db = await openDatabase();
    return new Promise<void>((resolve, reject) => {
        const transaction = db.transaction(STORE, 'readwrite');
        const store = transaction.objectStore(STORE);
        transaction.oncomplete = () => resolve();
        transaction.onabort = () => reject(transaction.error);
        if (!value && removeOnlySource) {
            const read = store.get(key);
            read.onsuccess = () => {
                if (read.result?.source === removeOnlySource) {
                    store.delete(key);
                }
            };
            return;
        }
        if (!value) {
            store.delete(key);
            return;
        }
        store.put(value);
        let count = 0;
        let bytes = 0;
        const request = store.index('validatedAt').openCursor(null, 'prev');
        request.onsuccess = () => {
            const cursor = request.result;
            if (!cursor) {
                return;
            }
            const entry: CachedUgcThumbnail = cursor.value;
            count += 1;
            bytes += entry.image.size;
            if (count > MAX_ENTRIES || bytes > MAX_BYTES) {
                cursor.delete();
            }
            cursor.continue();
        };
    });
}
