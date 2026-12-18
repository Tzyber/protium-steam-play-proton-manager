// ports-implementierung gegen tauri-plugins + rust-commands.
// Einzige Datei mit Tauri-Imports auf der Core-Seite.
import { getVersion } from "@tauri-apps/api/app";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import {
  BaseDirectory,
  exists as fsExists,
  mkdir,
  readTextFile,
  writeTextFile,
} from "@tauri-apps/plugin-fs";
import { ProtiumError } from "../errors.js";
import {
  isCanonicalAccountId,
  isRecord,
  isString,
  parseSafeAppId,
  requireArrayOf,
  validNonNegativeInteger,
} from "../guards.js";
import type {
  Cache,
  ConfigBackupEntry,
  ConfigBackupValues,
  DeleteResult,
  DirEntry,
  DirectorySize,
  DownloadProgressEvent,
  EnvironmentSnapshot,
  FileSystem,
  Http,
  InstallGeResult,
  InstallPhaseEvent,
  OrphanSaveHint,
  PendingDeleteInfo,
  Ports,
  PrefixVersion,
  RestoreTrashResult,
  Settings,
  System,
  TargetArch,
  TrashListing,
  UnavailableSystemCompatDir,
  WriteResult,
} from "../ports.js";
import { asSkipReason, type SkippedLibrary } from "../types.js";

const fs: FileSystem = {
  exists: (path) => invoke<boolean>("environment_exists", { path }),
  readTextFile: (path) => invoke<string>("environment_read_text", { path }),
  readFile: async (path) => {
    // rust liefert eine binäre ipc-response (raw bytes statt json-array)
    const bytes = await invoke<ArrayBuffer>("environment_read_binary", { path });
    return new Uint8Array(bytes);
  },
  async readDir(path) {
    const entries = await invoke<{ name: string; isDirectory: boolean; isSymlink: boolean }[]>(
      "environment_read_dir",
      { path },
    );
    return entries.map(
      (e): DirEntry => ({
        name: e.name,
        isDirectory: e.isDirectory,
        isSymlink: e.isSymlink,
      }),
    );
  },
};

// S-02: Netzabfragen laufen über `http_get` in Rust. URL-Allowlist, Header,
// Redirect-Verbot, 30-s-Timeout und Größenlimit liegen dort, nicht in der Webview.
const http: Http = {
  async get(url, opts) {
    const res = await invoke<{ status: number; text: string; etag: string | null }>("http_get", {
      url,
      ifNoneMatch: opts?.ifNoneMatch ?? null,
    });
    const headers: Record<string, string> = res.etag === null ? {} : { etag: res.etag };
    return {
      status: res.status,
      ok: res.status >= 200 && res.status < 300,
      text: res.text,
      headers,
    };
  },
};

function invalidSnapshot(): ProtiumError {
  return new ProtiumError(
    "unreadable",
    "invalid-environment-snapshot",
    "invalid-environment-snapshot",
  );
}

/** fail-closed-platzhalter für einen snapshot, der seine discovery-fehler
 *  nicht belegt: er steht auf der wurzel und meint den ganzen scan, nicht eine
 *  einzelne library (INV-2). */
function unavailableSentinel(steamRoot: string): SkippedLibrary[] {
  return [{ path: steamRoot, reason: "unverified" }];
}

/** discovery-fehler aus dem wire. fehlt das feld, ist es kein array oder ist
 *  ein eintrag kaputt, ist die liste als ganzes unbelegt: dann bleibt genau
 *  der sentinel. der grund wird nur hier normalisiert (`asSkipReason`). */
function parseUnavailableLibraries(value: unknown, steamRoot: string): SkippedLibrary[] {
  if (!Array.isArray(value)) return unavailableSentinel(steamRoot);
  const unavailableLibraries: SkippedLibrary[] = [];
  for (const entry of value) {
    if (!isRecord(entry) || typeof entry.path !== "string") {
      return unavailableSentinel(steamRoot);
    }
    unavailableLibraries.push({ path: entry.path, reason: asSkipReason(entry.reason) });
  }
  return unavailableLibraries;
}

function parseUnavailableSystemCompatDirs(value: unknown): UnavailableSystemCompatDir[] {
  if (value === undefined) return [];
  if (!Array.isArray(value)) throw invalidSnapshot();
  const out: UnavailableSystemCompatDir[] = [];
  for (const entry of value) {
    if (
      !isRecord(entry) ||
      typeof entry.path !== "string" ||
      entry.path.length === 0 ||
      typeof entry.code !== "string" ||
      entry.code.length === 0
    ) {
      throw invalidSnapshot();
    }
    out.push({ path: entry.path, code: entry.code });
  }
  return out;
}

/** wire-grenze des environment-snapshots: `invoke` liefert `unknown`, und ein
 *  fremdes oder unvollständiges format darf weder pfad noch grund ungeprüft in
 *  den scan tragen (INV-7, INV-2). `generation` wird als nicht-negative ganze
 *  zahl durchgereicht; die eigentliche INV-7-prüfung (>= 1) bleibt in
 *  `scanLocal`. */
export function parseEnvironmentSnapshot(raw: unknown): EnvironmentSnapshot {
  if (!isRecord(raw)) throw invalidSnapshot();
  const { steamRoot } = raw;
  const generation = validNonNegativeInteger(raw.generation);
  if (typeof steamRoot !== "string" || steamRoot.length === 0 || generation === null) {
    throw invalidSnapshot();
  }
  const libraries = requireArrayOf(raw.libraries, isString);
  const systemCompatDirs = requireArrayOf(raw.systemCompatDirs, isString);
  if (libraries === null || systemCompatDirs === null) throw invalidSnapshot();
  return {
    generation,
    steamRoot,
    libraries,
    unavailableLibraries: parseUnavailableLibraries(raw.unavailableLibraries, steamRoot),
    systemCompatDirs,
    unavailableSystemCompatDirs: parseUnavailableSystemCompatDirs(raw.unavailableSystemCompatDirs),
  };
}

function parseCanonicalStringMap(value: unknown): Record<string, string> | null {
  if (!isRecord(value)) return null;
  const out: Record<string, string> = {};
  for (const [key, entry] of Object.entries(value)) {
    const appId = parseSafeAppId(key);
    if (appId === null || String(appId) !== key || typeof entry !== "string") {
      return null;
    }
    out[key] = entry;
  }
  return out;
}

function invalidConfigBackupValues(): ProtiumError {
  return new ProtiumError("unreadable", "unreadable", "invalid config backup values");
}

/** Wire-Validierung für `read_config_backup_values`: nur bekannte Varianten,
 *  kanonische AppID-Keys, String-Werte und positive numerische Account-IDs. */
export function parseConfigBackupValues(raw: unknown): ConfigBackupValues {
  if (!isRecord(raw)) throw invalidConfigBackupValues();
  if (raw.kind === "config") {
    if (raw.globalDefault !== null && typeof raw.globalDefault !== "string") {
      throw invalidConfigBackupValues();
    }
    const compatMappings = parseCanonicalStringMap(raw.compatMappings);
    if (compatMappings === null) throw invalidConfigBackupValues();
    return {
      kind: "config",
      globalDefault: raw.globalDefault,
      compatMappings,
    };
  }
  if (raw.kind === "localconfig") {
    if (!isCanonicalAccountId(raw.accountId)) throw invalidConfigBackupValues();
    const launchOptions = parseCanonicalStringMap(raw.launchOptions);
    if (launchOptions === null) throw invalidConfigBackupValues();
    return {
      kind: "localconfig",
      accountId: raw.accountId,
      launchOptions,
    };
  }
  throw invalidConfigBackupValues();
}

const system: System = {
  geTargetArch: () => invoke<TargetArch>("ge_target_arch"),
  discoverSteamEnvironment: async () =>
    parseEnvironmentSnapshot(await invoke<unknown>("discover_steam_environment")),
  isSteamRunning: () => invoke<boolean>("is_steam_running"),
  dirSize: (path) => invoke<DirectorySize>("dir_size", { path }),
  batchDirSizes: (paths) => invoke<Record<string, DirectorySize>>("batch_dir_sizes", { paths }),
  // rust liefert serde-camelCase direkt (isDirectory); einen zweiten wire-namen
  // für denselben eintrag gibt es nicht mehr (P10a/FR-4).
  listTrashEntries: (library) => invoke<TrashListing>("list_trash_entries", { library }),
  restoreTrashEntry: (library, entryName) =>
    invoke<RestoreTrashResult>("restore_trash_entry", { library, entryName }),
  pathIdentity: (path) =>
    invoke<{ realpath: string; dev: string; ino: string }>("path_identity", { path }),
  installGeProton: (params) =>
    invoke<InstallGeResult>("install_ge_proton", {
      steamRoot: params.steamRoot,
      releaseTag: params.releaseTag,
      downloadUrl: params.downloadUrl,
      downloadId: params.downloadId,
      locale: params.locale,
    }),
  cancelDownload: (downloadId) => invoke<void>("cancel_download", { downloadId }),
  // Die Event-API von Tauri bleibt hier: die UI-Schicht kennt nur diese zwei
  // Abos, damit ein Ladeprogress-Listener kein Tauri-Import in einem Store ist.
  onDownloadProgress: (handler) =>
    listen<DownloadProgressEvent>("download-progress", (event) => handler(event.payload)),
  onInstallPhase: (handler) =>
    listen<InstallPhaseEvent>("install-phase", (event) => handler(event.payload)),
  prepareDelete: (request) =>
    invoke<PendingDeleteInfo>("prepare_delete", {
      request: {
        targetType: request.targetType,
        path: request.path,
        steamRoot: request.steamRoot,
      },
    }),
  executeDelete: (token) => invoke<DeleteResult>("execute_delete", { token }),
  cancelDelete: (token) => invoke<void>("cancel_delete", { token }),
  saveLaunchOptions: (steamRoot, accountId, appId, launchOptions) =>
    invoke<WriteResult>("save_launch_options", {
      steamRoot,
      accountId,
      appId,
      launchOptions,
    }),
  saveCompatTool: (steamRoot, appId, toolName) =>
    invoke<WriteResult>("save_compat_tool", {
      steamRoot,
      appId,
      toolName,
    }),
  saveGlobalDefaultCompatTool: (steamRoot, toolName) =>
    invoke<WriteResult>("save_global_default_compat_tool", {
      steamRoot,
      toolName,
    }),
  saveCompatToolsBulk: (steamRoot, entries) =>
    invoke<WriteResult>("save_compat_tools_bulk", {
      steamRoot,
      entries,
    }),
  saveLaunchOptionsBulk: (steamRoot, accountId, entries) =>
    invoke<WriteResult>("save_launch_options_bulk", {
      steamRoot,
      accountId,
      entries,
    }),
  // eigener command statt plugin-opener: dessen PATH-lookup nimmt im appimage
  // das gebündelte xdg-open, das auf kde-systemen lautlos scheitert.
  openExternal: (url) => invoke<void>("open_external", { url }),
  launchGame: (appId) => invoke<void>("open_external", { url: `steam://rungameid/${appId}` }),
  openPrefixFolder: (library, appId) => invoke<void>("open_prefix_folder", { library, appId }),
  readPrefixVersions: (entries) => invoke<PrefixVersion[]>("read_prefix_versions", { entries }),
  inspectOrphanSaves: (entries) => invoke<OrphanSaveHint[]>("inspect_orphan_saves", { entries }),
  listConfigBackups: () => invoke<ConfigBackupEntry[]>("list_config_backups"),
  readConfigBackupValues: async (fileName) =>
    parseConfigBackupValues(await invoke<unknown>("read_config_backup_values", { fileName })),
  openBackupsFolder: () => invoke<void>("open_backups_folder"),
  logDiagnostic: (level, message) => invoke<void>("log_diagnostic", { level, message }),
  appVersion: () => getVersion(),
  readLogTail: () => invoke<string>("read_log_tail"),
  openLogsFolder: () => invoke<void>("open_logs_folder"),
};

// cache als json-dateien unter dem app-cache-dir
// spiegel zu $APPCACHE/cache in capabilities/default.json: der webview-scope
// endet dort, damit $APPCACHE/backups (volle config.vdf) unlesbar bleibt (S-03).
const CACHE_SUBDIR = "cache";
let cacheDirReady: Promise<void> | null = null;
function ensureCacheDir(): Promise<void> {
  cacheDirReady ??= mkdir(CACHE_SUBDIR, { baseDir: BaseDirectory.AppCache, recursive: true }).catch(
    () => {},
  );
  return cacheDirReady;
}
function cacheFile(key: string): string {
  return `${CACHE_SUBDIR}/${cacheFileHash(key)}.json`;
}

// Dateiname als Hash des Schlüssels (K-03): die frühere Sanitisierung
// (`key.replace(/[^a-zA-Z0-9._-]/g, "_")`) ließ "protondb:1" und "protondb_1"
// in dieselbe Datei fallen und Werte still überschreiben. FNV-1a (64 bit) ist
// deterministisch und bounded; die Umsetzung ist hier selbst geschrieben, die
// Konstanten stammen aus der veröffentlichten Spezifikation des Verfahrens.
// Bereits vorhandene, anders benannte Dateien werden nicht mehr getroffen und
// wie ein Cache-Miss behandelt; ein unbekannter Dateiname erzeugt bewusst
// keinen Fehlerpfad.
const FNV_OFFSET_BASIS = 0xcbf29ce484222325n;
const FNV_PRIME = 0x100000001b3n;
const FNV_MASK = 0xffffffffffffffffn;
const CACHE_KEY_ENCODER = new TextEncoder();

function cacheFileHash(key: string): string {
  let hash = FNV_OFFSET_BASIS;
  for (const byte of CACHE_KEY_ENCODER.encode(key)) {
    hash = ((hash ^ BigInt(byte)) * FNV_PRIME) & FNV_MASK;
  }
  return hash.toString(16).padStart(16, "0");
}

const cache: Cache = {
  async get(key) {
    try {
      await ensureCacheDir();
      const file = cacheFile(key);
      if (!(await fsExists(file, { baseDir: BaseDirectory.AppCache }))) return null;
      return await readTextFile(file, { baseDir: BaseDirectory.AppCache });
    } catch {
      return null;
    }
  },
  async set(key, value) {
    try {
      await ensureCacheDir();
      await writeTextFile(cacheFile(key), value, { baseDir: BaseDirectory.AppCache });
    } catch {
      // Ein Cache-Schreibfehler darf frische Daten nicht verwerfen.
    }
  },
};

const settings: Settings = {
  load: () => invoke<string | null>("load_app_settings"),
  save: (value) => invoke<void>("save_app_settings", { value }),
};

export const tauriPorts: Ports = { fs, http, system, cache, settings };
