// einzige schnittstelle von core zur außenwelt: adapter implementieren, tests mocken.

import type { SkippedLibrary } from "./types.js";

export interface DirEntry {
  name: string;
  isDirectory: boolean;
  isSymlink: boolean;
}

export interface TrashListing {
  /** kanonischer papierkorb-pfad, den das backend gelesen hat */
  dir: string;
  /** false = kein papierkorb vorhanden (normalfall, kein fehler) */
  present: boolean;
  entries: DirEntry[];
}

export interface FileSystem {
  exists(path: string): Promise<boolean>;
  readTextFile(path: string): Promise<string>;
  readFile(path: string): Promise<Uint8Array>;
  readDir(path: string): Promise<DirEntry[]>;
}

export interface HttpResponse {
  status: number;
  ok: boolean;
  text: string;
  headers: Record<string, string>;
}

export interface Http {
  get(url: string, opts?: { ifNoneMatch?: string }): Promise<HttpResponse>;
}

export interface PathIdentity {
  realpath: string;
  dev: string; // string: große inodes überschreiten JS-number-präzision
  ino: string;
}

export type TargetArch = "x86_64" | "aarch64";

export interface UnavailableSystemCompatDir {
  path: string;
  code: string;
}

export interface EnvironmentSnapshot {
  generation: number;
  steamRoot: string;
  libraries: string[];
  /** Discovery-Fehler des Backends; `libraries` enthält nur die erfolgreichen Pfade. */
  unavailableLibraries: SkippedLibrary[];
  systemCompatDirs: string[];
  /** system-compat-verzeichnisse, die das backend verworfen hat; das feld ist
   *  Pflicht, weil der wire-snapshot es immer serialisiert. */
  unavailableSystemCompatDirs: UnavailableSystemCompatDir[];
}

/** Phase eines GE-Installationslaufs, wie sie das Backend meldet. */
export type InstallPhase = "queued" | "downloading" | "verifying" | "extracting";

/** Payload des Fortschritts-Events (Backend: `download-progress`). */
export interface DownloadProgressEvent {
  id: string;
  downloaded: number;
  total: number | null;
}

/** Payload des Phasen-Events (Backend: `install-phase`). */
export interface InstallPhaseEvent {
  id: string;
  phase: InstallPhase;
  verified: boolean;
}

export type DirectorySize =
  | { status: "measured"; sizeBytes: number }
  | { status: "missing" }
  | { status: "failed"; detail?: string };

export interface PrefixVersionRequest {
  appId: number;
  library: string;
}

export type PrefixMetaState = "ok" | "missing" | "unreadable" | "unclear";

export interface PrefixVersion {
  appId: number;
  library: string;
  state: PrefixMetaState;
  version?: string;
  toolDir?: string;
}

export interface OrphanSaveRequest {
  appId: number;
  library: string;
}

export type OrphanSaveState = "found" | "empty" | "unknown";

export interface OrphanSaveHint {
  appId: number;
  library: string;
  state: OrphanSaveState;
  fileCount: number;
  latestModifiedSecs?: number;
}

export interface System {
  /** Liefert ausschließlich die vom Rust-Backend kompilierte GE-Zielarchitektur. */
  geTargetArch(): Promise<TargetArch>;
  isSteamRunning(): Promise<boolean>;
  dirSize(path: string): Promise<DirectorySize>;
  /** Liefert für jeden angeforderten Pfad einen expliziten Status. */
  batchDirSizes(paths: string[]): Promise<Record<string, DirectorySize>>;
  /** entdeckt und ersetzt den atomaren, backendautorisierten Environment-Snapshot. */
  discoverSteamEnvironment(): Promise<EnvironmentSnapshot>;
  /** `(dev, ino)` zur Library-Deduplizierung; eine nicht erreichbare datei ist
   *  eine rejection, kein stiller leerwert (5.10). */
  pathIdentity(path: string): Promise<PathIdentity>;
  /** Installiert ein GE-Proton-Release atomar, mit Hash-Verifikation und Swap-Schutz. */
  installGeProton(params: GeInstallParams): Promise<InstallGeResult>;
  /** Bricht den Download ab und räumt die partielle Datei auf. */
  cancelDownload(downloadId: string): Promise<void>;
  /** Abonniert die Fortschritts-Events des Backends; liefert den Unlisten-Handle. */
  onDownloadProgress(handler: (event: DownloadProgressEvent) => void): Promise<() => void>;
  /** Abonniert die Phasen-Events des Backends; liefert den Unlisten-Handle. */
  onInstallPhase(handler: (event: InstallPhaseEvent) => void): Promise<() => void>;
  /** Bereitet eine Löschung vor (frischer Live-Zustandsabgleich, Token-Generierung). */
  prepareDelete(request: PrepareDeleteRequest): Promise<PendingDeleteInfo>;
  /** Führt die vorbereitete Löschung nach Bestätigung im Hauptfenster aus. */
  executeDelete(token: string): Promise<DeleteResult>;
  /** Gibt ein vorbereitetes Lösch-Token vor Ablauf der TTL frei. */
  cancelDelete(token: string): Promise<void>;
  /** Speichert Startoptionen in `localconfig.vdf` via backendkontrolliertem Write-Gate. */
  saveLaunchOptions(
    steamRoot: string,
    accountId: string,
    appId: number,
    launchOptions: string,
  ): Promise<WriteResult>;
  /** Speichert Compat-Tool-Mapping in `config.vdf` via backendkontrolliertem Write-Gate. */
  saveCompatTool(steamRoot: string, appId: number, toolName: string | null): Promise<WriteResult>;
  /** Setzt oder entfernt den globalen Proton-Standard (`CompatToolMapping["0"]`). */
  saveGlobalDefaultCompatTool(steamRoot: string, toolName: string | null): Promise<WriteResult>;
  /** Speichert mehrere Compat-Tool-Mappings atomar in `config.vdf` (1 Backup, 1 Rename). */
  saveCompatToolsBulk(steamRoot: string, entries: CompatToolBulkEntry[]): Promise<WriteResult>;
  /** Speichert mehrere Startoptionen atomar in `localconfig.vdf` (1 Backup, 1 Rename). */
  saveLaunchOptionsBulk(
    steamRoot: string,
    accountId: string,
    entries: LaunchOptionsBulkEntry[],
  ): Promise<WriteResult>;
  /** listet <library>/steamapps/.protium-trash über den aktuellen Backend-Snapshot. */
  listTrashEntries(library: string): Promise<TrashListing>;
  /** stellt ein compatdata-Prefix atomar aus `.protium-trash` wieder her (F5). */
  restoreTrashEntry(library: string, entryName: string): Promise<RestoreTrashResult>;
  /** url im system-browser öffnen; erlaubte schemata prüft das backend. */
  openExternal(url: string): Promise<void>;
  /** spiel über den steam://-handler starten. */
  launchGame(appId: number): Promise<void>;
  openPrefixFolder(library: string, appId: number): Promise<void>;
  /** Liest sanitisierte Prefix-Metadaten (version/toolDir) ohne Rohpfade. */
  readPrefixVersions(entries: PrefixVersionRequest[]): Promise<PrefixVersion[]>;
  /** Prueft Standard-Spielstandordner in verwaisten Prefixen ohne Dateinamen. */
  inspectOrphanSaves(entries: OrphanSaveRequest[]): Promise<OrphanSaveHint[]>;
  listConfigBackups(): Promise<ConfigBackupEntry[]>;
  /** Liest die Werte eines Backups typisiert (INV-T): nur Compat-Zuordnungen
   *  bzw. Startoptionen; Tokens und Rohdaten bleiben im Backend. */
  readConfigBackupValues(fileName: string): Promise<ConfigBackupValues>;
  openBackupsFolder(): Promise<void>;
  logDiagnostic(level: "info" | "warn" | "error", message: string): Promise<void>;
  appVersion(): Promise<string>;
  readLogTail(): Promise<string>;
  openLogsFolder(): Promise<void>;
}

type DeleteTargetType = "orphan" | "trash" | "compatTool" | "extractLeftover" | "gamePrefix";

export interface PrepareDeleteRequest {
  targetType: DeleteTargetType;
  path: string;
  steamRoot: string;
}

/** feldtyp von `PendingDeleteInfo.consequences`; kein fremdimport, deshalb nicht
 *  exportiert (K-13). */
interface DeleteConsequence {
  path: string;
  action: "trash" | "permanentDelete";
  description: string;
  affectedAppIds?: number[];
  affectsGlobalDefault?: boolean;
  /** FR-8: betroffene apps sind unbekannt (tool-VDF war nicht lesbar); legacy
   *  payloads ohne das feld gelten als `false`. */
  impactUnknown?: boolean;
}

export interface PendingDeleteInfo {
  token: string;
  expiresAt: number;
  targetType: DeleteTargetType;
  targetPath: string;
  consequences: DeleteConsequence[];
}

export interface DeleteResult {
  /** Pfad der abgeschlossenen Mutation; ein Fehlschlag ist eine Rejection. */
  deletedPath: string;
}

export interface RestoreTrashResult {
  restoredPath: string;
  appId: number;
}

export interface GeInstallParams {
  steamRoot: string;
  releaseTag: string;
  downloadUrl: string;
  downloadId: string;
  /** Nur `de` oder `en`. Der Dialogtext steht im Backend. */
  locale: "de" | "en";
}

export type InstallGeResult = "verified" | "unverified";

export type WriteResult = "written" | "unchanged";

export interface CompatToolBulkEntry {
  appId: number;
  toolName: string | null;
}

export interface LaunchOptionsBulkEntry {
  appId: number;
  launchOptions: string;
}

/** eintrag der backup-übersicht in der verlaufsansicht (wire: `list_config_backups`). */
export interface ConfigBackupEntry {
  fileName: string;
  kind: "localconfig" | "config";
  targetId: string;
  timestampMs: number;
  sizeBytes: number;
}

/** typisierte Werte eines Backups. Die Mapping-Schlüssel sind Dezimal-Strings
 *  der AppIDs, wie in JSON. */
export type ConfigBackupValues =
  | { kind: "config"; globalDefault: string | null; compatMappings: Record<string, string> }
  | { kind: "localconfig"; accountId: string; launchOptions: Record<string, string> };

/** persistenter key/value-cache (protondb TTL, github etag). */
export interface Cache {
  get(key: string): Promise<string | null>;
  set(key: string, value: string): Promise<void>;
}

/** persistente app-einstellungen als opaker string; das schema liegt in der UI (INV-5). */
export interface Settings {
  load(): Promise<string | null>;
  save(value: string): Promise<void>;
}

export interface Ports {
  fs: FileSystem;
  http: Http;
  system: System;
  cache: Cache;
  settings: Settings;
}
