// IndexedDB world persistence with lossless one-time legacy localStorage migration.

const DB_NAME = 'blockheads_classic_db';
const DB_VERSION = 1;
const STORE_WORLDS = 'worlds';
const STORE_LEGACY_BACKUPS = 'legacy_backups';
const LEGACY_SAVE_KEY = 'blockheads_classic_save_v1';

const memoryWorlds = new Map();
const memoryBackups = [];
let dbPromise = null;

export function resolveSlotKey(seedParam) {
  if (seedParam !== null && seedParam !== undefined && seedParam !== '') {
    return `seed:${seedParam}`;
  }
  return 'active';
}

function openDb() {
  if (dbPromise) return dbPromise;
  dbPromise = new Promise((resolve) => {
    try {
      if (typeof indexedDB === 'undefined' || !indexedDB) {
        resolve(null);
        return;
      }
      const req = indexedDB.open(DB_NAME, DB_VERSION);
      req.onupgradeneeded = () => {
        const db = req.result;
        if (!db.objectStoreNames.contains(STORE_WORLDS)) {
          db.createObjectStore(STORE_WORLDS, { keyPath: 'key' });
        }
        if (!db.objectStoreNames.contains(STORE_LEGACY_BACKUPS)) {
          db.createObjectStore(STORE_LEGACY_BACKUPS, { keyPath: 'id' });
        }
      };
      req.onsuccess = () => resolve(req.result);
      req.onerror = () => resolve(null);
      req.onblocked = () => resolve(null);
    } catch {
      resolve(null);
    }
  });
  return dbPromise;
}

function runTx(db, storeName, mode, op) {
  return new Promise((resolve, reject) => {
    try {
      const tx = db.transaction(storeName, mode);
      const store = tx.objectStore(storeName);
      let resultValue;
      const req = op(store);
      if (req) {
        req.onsuccess = () => {
          resultValue = req.result;
        };
      }
      tx.oncomplete = () => resolve(resultValue);
      tx.onerror = () => reject(tx.error || new Error('IndexedDB transaction failed'));
      tx.onabort = () => reject(tx.error || new Error('IndexedDB transaction aborted'));
    } catch (err) {
      reject(err);
    }
  });
}

function readLegacyRaw() {
  try {
    return window.localStorage.getItem(LEGACY_SAVE_KEY);
  } catch {
    return null;
  }
}

function removeLegacyRaw() {
  try {
    window.localStorage.removeItem(LEGACY_SAVE_KEY);
  } catch {
    // Ignore storage removal errors in restricted browsing contexts.
  }
}

export async function saveWorld(slotKey, saveJson) {
  if (!slotKey || typeof saveJson !== 'string' || !saveJson) {
    return false;
  }
  memoryWorlds.set(slotKey, saveJson);
  const db = await openDb();
  if (!db) {
    return true;
  }
  try {
    await runTx(db, STORE_WORLDS, 'readwrite', (store) =>
      store.put({
        key: slotKey,
        saveJson,
        updatedAt: Date.now(),
      }),
    );
    return true;
  } catch {
    return false;
  }
}

export async function clearWorld(slotKey) {
  if (!slotKey) return false;
  memoryWorlds.delete(slotKey);
  const db = await openDb();
  if (!db) {
    return true;
  }
  try {
    await runTx(db, STORE_WORLDS, 'readwrite', (store) => store.delete(slotKey));
    return true;
  } catch {
    return false;
  }
}

function isNonEmptyString(val) {
  return typeof val === 'string' && val.trim().length > 0;
}

function isPlainObject(val) {
  return Boolean(val) && typeof val === 'object' && !Array.isArray(val);
}

function isPlausibleV2Archive(parsed) {
  if (!isPlainObject(parsed)) return false;
  if (parsed.version !== 2) return false;
  if (!Number.isInteger(parsed.seed) || parsed.seed < 0 || parsed.seed > 0xffffffff) {
    return false;
  }
  if (!isPlainObject(parsed.rules)) return false;
  if (!Number.isInteger(parsed.width) || parsed.width < 64 || parsed.width > 1024) {
    return false;
  }
  if (!Number.isInteger(parsed.height) || parsed.height < 64 || parsed.height > 256) {
    return false;
  }
  if (
    !Array.isArray(parsed.origin_surface_y) ||
    parsed.origin_surface_y.length !== parsed.width ||
    !Array.isArray(parsed.column_biome) ||
    parsed.column_biome.length !== parsed.width
  ) {
    return false;
  }
  if (
    !isNonEmptyString(parsed.tiles_rle_b64) ||
    !isNonEmptyString(parsed.backwalls_rle_b64) ||
    !isNonEmptyString(parsed.fluid_rle_b64) ||
    !isNonEmptyString(parsed.frozen_fluid_rle_b64) ||
    !isNonEmptyString(parsed.wire_flags_rle_b64) ||
    !isNonEmptyString(parsed.explored_rle_b64)
  ) {
    return false;
  }
  if (
    !Array.isArray(parsed.blockheads) ||
    parsed.blockheads.length < 1 ||
    parsed.blockheads.length > 5
  ) {
    return false;
  }
  if (
    !Number.isInteger(parsed.active_blockhead) ||
    parsed.active_blockhead < 0 ||
    parsed.active_blockhead >= parsed.blockheads.length
  ) {
    return false;
  }
  if (!isPlainObject(parsed.counters)) return false;
  if (
    !Number.isFinite(parsed.time_of_day) ||
    !Number.isFinite(parsed.camera_x) ||
    !Number.isFinite(parsed.camera_y) ||
    !Number.isFinite(parsed.zoom)
  ) {
    return false;
  }
  return true;
}

export async function archiveCorruptWorld(slotKey, raw, recoveredSeed = null) {
  if (!raw || typeof raw !== 'string') return false;
  const backupRecord = {
    id: `corrupt_${Date.now()}`,
    archivedAt: new Date().toISOString(),
    recoveredSeed:
      typeof recoveredSeed === 'number' && Number.isFinite(recoveredSeed) ? recoveredSeed : null,
    raw,
  };
  memoryBackups.push(backupRecord);
  if (slotKey) {
    memoryWorlds.delete(slotKey);
  }
  const db = await openDb();
  if (!db) return true;
  try {
    await runTx(db, STORE_LEGACY_BACKUPS, 'readwrite', (store) => store.put(backupRecord));
    if (slotKey) {
      await runTx(db, STORE_WORLDS, 'readwrite', (store) => store.delete(slotKey));
    }
    return true;
  } catch {
    return false;
  }
}

export async function loadWorld(slotKey) {
  const db = await openDb();
  let existing = null;

  if (db) {
    try {
      const record = await runTx(db, STORE_WORLDS, 'readonly', (store) => store.get(slotKey));
      if (record && typeof record.saveJson === 'string' && record.saveJson.trim()) {
        existing = record.saveJson;
        memoryWorlds.set(slotKey, existing);
      }
    } catch {
      existing = memoryWorlds.get(slotKey) || null;
    }
  } else {
    existing = memoryWorlds.get(slotKey) || null;
  }

  if (existing) {
    return { saveJson: existing, migrated: false, legacyNotice: null, recoveredSeed: null };
  }

  // Gate one-time legacy localStorage migration strictly on the unseeded 'active' slot.
  if (slotKey !== 'active') {
    return { saveJson: null, migrated: false, legacyNotice: null, recoveredSeed: null };
  }

  const legacyRaw = readLegacyRaw();
  if (!legacyRaw) {
    return { saveJson: null, migrated: false, legacyNotice: null, recoveredSeed: null };
  }

  let parsed = null;
  try {
    parsed = JSON.parse(legacyRaw);
  } catch {
    parsed = null;
  }

  const recoveredSeed =
    typeof parsed?.seed === 'number' && Number.isInteger(parsed.seed) && parsed.seed >= 0
      ? parsed.seed >>> 0
      : null;

  if (isPlausibleV2Archive(parsed)) {
    if (db) {
      try {
        await runTx(db, STORE_WORLDS, 'readwrite', (store) =>
          store.put({
            key: slotKey,
            saveJson: legacyRaw,
            updatedAt: Date.now(),
          }),
        );
        removeLegacyRaw();
      } catch {
        // Keep legacy key untouched if IndexedDB commit fails.
      }
    }
    memoryWorlds.set(slotKey, legacyRaw);
    return {
      saveJson: legacyRaw,
      migrated: true,
      recoveredSeed,
      legacyNotice: '기존 저장 데이터를 IndexedDB로 안전하게 이전했습니다.',
    };
  }

  const backupRecord = {
    id: `legacy_${Date.now()}`,
    archivedAt: new Date().toISOString(),
    recoveredSeed,
    raw: legacyRaw,
  };
  memoryBackups.push(backupRecord);
  if (db) {
    try {
      await runTx(db, STORE_LEGACY_BACKUPS, 'readwrite', (store) => store.put(backupRecord));
      removeLegacyRaw();
    } catch {
      // Keep legacy key untouched if archive transaction fails.
    }
  }

  const isCorruptV2 = Boolean(parsed && parsed.version === 2);
  return {
    saveJson: null,
    migrated: false,
    recoveredSeed: backupRecord.recoveredSeed,
    legacyNotice: isCorruptV2
      ? '손상된 기존 저장 데이터를 백업 보관함에 보존하고 v1.6 클래식 월드를 새로 시작했습니다.'
      : '이전 버전 저장 데이터를 백업 보관함에 보존하고 v1.6 클래식 월드를 새로 시작했습니다.',
  };
}
