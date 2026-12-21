// typisierter Voll-Fake der Ports-Grenze: Tests überschreiben nur die
// tatsächlich genutzten Methoden, der Rest bleibt ein harmloser vi.fn-Stub.
import { vi } from "vitest";
import type {
  CompatToolBulkEntry,
  DownloadProgressEvent,
  InstallPhaseEvent,
  LaunchOptionsBulkEntry,
  OrphanSaveRequest,
  Ports,
  PrefixVersionRequest,
  PrepareDeleteRequest,
} from "../../src/core/ports";

export interface PartialPorts {
  fs?: Partial<Ports["fs"]>;
  http?: Partial<Ports["http"]>;
  system?: Partial<Ports["system"]>;
  cache?: Partial<Ports["cache"]>;
  settings?: Partial<Ports["settings"]>;
}

export function fakePorts(overrides: PartialPorts = {}): Ports {
  return {
    fs: {
      exists: vi.fn(async (_path: string) => false),
      readTextFile: vi.fn(async (_path: string) => ""),
      readFile: vi.fn(async (_path: string) => new Uint8Array()),
      readDir: vi.fn(async (_path: string) => []),
      ...overrides.fs,
    },
    http: {
      get: vi.fn(async (_url: string, _opts?: { ifNoneMatch?: string }) => ({
        status: 200,
        ok: true,
        text: "",
        headers: {},
      })),
      ...overrides.http,
    },
    system: {
      geTargetArch: vi.fn(async () => "x86_64" as const),
      isSteamRunning: vi.fn(async () => false),
      dirSize: vi.fn(async (_path: string) => ({ status: "missing" as const })),
      batchDirSizes: vi.fn(async (paths: string[]) =>
        Object.fromEntries(paths.map((path) => [path, { status: "missing" as const }])),
      ),
      discoverSteamEnvironment: vi.fn(async () => ({
        generation: 1,
        steamRoot: "",
        libraries: [],
        unavailableLibraries: [],
        systemCompatDirs: [],
        unavailableSystemCompatDirs: [],
      })),
      pathIdentity: vi.fn(async (path: string) => ({ realpath: path, dev: "0", ino: "0" })),
      installGeProton: vi.fn(async () => "verified" as const),
      cancelDownload: vi.fn(async (_downloadId: string) => {}),
      onDownloadProgress: vi.fn(
        async (_handler: (event: DownloadProgressEvent) => void) => () => {},
      ),
      onInstallPhase: vi.fn(async (_handler: (event: InstallPhaseEvent) => void) => () => {}),
      prepareDelete: vi.fn(async (request: PrepareDeleteRequest) => ({
        token: "",
        expiresAt: 0,
        targetType: request.targetType,
        targetPath: request.path,
        consequences: [],
      })),
      executeDelete: vi.fn(async (_token: string) => ({ deletedPath: "" })),
      cancelDelete: vi.fn(async (_token: string) => {}),
      saveLaunchOptions: vi.fn(
        async (_steamRoot: string, _accountId: string, _appId: number, _launchOptions: string) =>
          "written" as const,
      ),
      saveCompatTool: vi.fn(
        async (_steamRoot: string, _appId: number, _toolName: string | null) => "written" as const,
      ),
      saveGlobalDefaultCompatTool: vi.fn(
        async (_steamRoot: string, _toolName: string | null) => "written" as const,
      ),
      saveCompatToolsBulk: vi.fn(
        async (_steamRoot: string, _entries: CompatToolBulkEntry[]) => "written" as const,
      ),
      saveLaunchOptionsBulk: vi.fn(
        async (_steamRoot: string, _accountId: string, _entries: LaunchOptionsBulkEntry[]) =>
          "written" as const,
      ),
      listTrashEntries: vi.fn(async (_library: string) => ({
        dir: "",
        present: false,
        entries: [],
      })),
      restoreTrashEntry: vi.fn(async (_library: string, _entryName: string) => ({
        restoredPath: "",
        appId: 0,
      })),
      openExternal: vi.fn(async (_url: string) => {}),
      launchGame: vi.fn(async (_appId: number) => {}),
      openPrefixFolder: vi.fn(async (_library: string, _appId: number) => {}),
      readPrefixVersions: vi.fn(async (_entries: PrefixVersionRequest[]) => []),
      inspectOrphanSaves: vi.fn(async (_entries: OrphanSaveRequest[]) => []),
      listConfigBackups: vi.fn(async () => []),
      readConfigBackupValues: vi.fn(async (_fileName: string) => ({
        kind: "config" as const,
        globalDefault: null,
        compatMappings: {},
      })),
      openBackupsFolder: vi.fn(async () => {}),
      logDiagnostic: vi.fn(async (_level: "info" | "warn" | "error", _message: string) => {}),
      appVersion: vi.fn(async () => "0.0.0"),
      readLogTail: vi.fn(async () => ""),
      openLogsFolder: vi.fn(async () => {}),
      ...overrides.system,
    },
    cache: {
      get: vi.fn(async (_key: string) => null),
      set: vi.fn(async (_key: string, _value: string) => {}),
      ...overrides.cache,
    },
    settings: {
      load: vi.fn(async () => null),
      save: vi.fn(async (_value: string) => {}),
      ...overrides.settings,
    },
  };
}
