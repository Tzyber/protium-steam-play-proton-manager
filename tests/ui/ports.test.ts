import { beforeEach, describe, expect, it, vi } from "vitest";

const mockInvoke = vi.hoisted(() =>
  vi.fn<(command: string, args?: Record<string, unknown>) => Promise<unknown>>(
    async () => undefined,
  ),
);
const mockGetVersion = vi.hoisted(() => vi.fn(async () => "0.11.5"));

vi.mock("@tauri-apps/api/core", () => ({ invoke: mockInvoke }));
vi.mock("@tauri-apps/api/app", () => ({ getVersion: mockGetVersion }));
vi.mock("@tauri-apps/plugin-fs", () => ({
  BaseDirectory: {},
  exists: vi.fn(),
  mkdir: vi.fn(),
  readTextFile: vi.fn(),
  writeTextFile: vi.fn(),
}));

import * as adapter from "../../src/core/adapters/tauri";
import { ports } from "../../src/ui/ports";

beforeEach(() => {
  mockInvoke.mockReset();
  mockInvoke.mockResolvedValue(undefined);
  mockGetVersion.mockReset();
  mockGetVersion.mockResolvedValue("0.11.5");
});

describe("Composition-Root der UI", () => {
  it("reicht genau die Adapter-Ports durch", () => {
    expect(ports).toBe(adapter.tauriPorts);
  });

  it("lässt neben tauriPorts keinen zweiten Aufrufpfad im Adapter", () => {
    expect(Object.keys(adapter).sort()).toEqual([
      "parseConfigBackupValues",
      "parseEnvironmentSnapshot",
      "tauriPorts",
    ]);
  });
});

interface IpcCase {
  method: string;
  call: () => Promise<unknown>;
  command: string;
  args?: Record<string, unknown>;
  expected?: unknown;
}

// P10a/FR-1: die neun bisherigen freien Funktionen sind System-Methoden.
const ipcCases: IpcCase[] = [
  {
    method: "openExternal",
    call: () => ports.system.openExternal("https://example.com/spiel"),
    command: "open_external",
    args: { url: "https://example.com/spiel" },
  },
  {
    method: "launchGame",
    call: () => ports.system.launchGame(570),
    command: "open_external",
    args: { url: "steam://rungameid/570" },
  },
  {
    method: "openPrefixFolder",
    call: () => ports.system.openPrefixFolder("/library", 620),
    command: "open_prefix_folder",
    args: { library: "/library", appId: 620 },
  },
  {
    method: "readPrefixVersions",
    call: () => ports.system.readPrefixVersions([{ appId: 620, library: "/library" }]),
    command: "read_prefix_versions",
    args: { entries: [{ appId: 620, library: "/library" }] },
    expected: [],
  },
  {
    method: "inspectOrphanSaves",
    call: () => ports.system.inspectOrphanSaves([{ appId: 999, library: "/library" }]),
    command: "inspect_orphan_saves",
    args: { entries: [{ appId: 999, library: "/library" }] },
    expected: [],
  },
  {
    method: "listConfigBackups",
    call: () => ports.system.listConfigBackups(),
    command: "list_config_backups",
    expected: [],
  },
  {
    method: "readConfigBackupValues",
    call: () => ports.system.readConfigBackupValues("config-620-1700000000.vdf"),
    command: "read_config_backup_values",
    args: { fileName: "config-620-1700000000.vdf" },
    expected: { kind: "config", globalDefault: null, compatMappings: { "620": "GE-Proton9-27" } },
  },
  {
    method: "readConfigBackupValues localconfig",
    call: () => ports.system.readConfigBackupValues("localconfig-12345-1700000000.vdf"),
    command: "read_config_backup_values",
    args: { fileName: "localconfig-12345-1700000000.vdf" },
    expected: { kind: "localconfig", accountId: "12345", launchOptions: { "620": "-novid" } },
  },
  {
    method: "openBackupsFolder",
    call: () => ports.system.openBackupsFolder(),
    command: "open_backups_folder",
  },
  {
    method: "logDiagnostic",
    call: () => ports.system.logDiagnostic("warn", "Testwarnung"),
    command: "log_diagnostic",
    args: { level: "warn", message: "Testwarnung" },
  },
  {
    method: "readLogTail",
    call: () => ports.system.readLogTail(),
    command: "read_log_tail",
    expected: "zeile",
  },
  {
    method: "openLogsFolder",
    call: () => ports.system.openLogsFolder(),
    command: "open_logs_folder",
  },
  {
    method: "restoreTrashEntry",
    call: () => ports.system.restoreTrashEntry("/library", "compatdata_620_1700000000"),
    command: "restore_trash_entry",
    args: { library: "/library", entryName: "compatdata_620_1700000000" },
    expected: { restoredPath: "/library/steamapps/compatdata/620", appId: 620 },
  },
  {
    method: "saveGlobalDefaultCompatTool",
    call: () => ports.system.saveGlobalDefaultCompatTool("/steam", "GE-Proton9-27"),
    command: "save_global_default_compat_tool",
    args: { steamRoot: "/steam", toolName: "GE-Proton9-27" },
    expected: "written",
  },
  {
    method: "saveGlobalDefaultCompatTool mit null",
    call: () => ports.system.saveGlobalDefaultCompatTool("/steam", null),
    command: "save_global_default_compat_tool",
    args: { steamRoot: "/steam", toolName: null },
    expected: "written",
  },
  {
    method: "saveCompatToolsBulk",
    call: () =>
      ports.system.saveCompatToolsBulk("/steam", [
        { appId: 620, toolName: "GE-Proton9-27" },
        { appId: 730, toolName: null },
      ]),
    command: "save_compat_tools_bulk",
    args: {
      steamRoot: "/steam",
      entries: [
        { appId: 620, toolName: "GE-Proton9-27" },
        { appId: 730, toolName: null },
      ],
    },
    expected: "written",
  },
  {
    method: "saveLaunchOptionsBulk",
    call: () =>
      ports.system.saveLaunchOptionsBulk("/steam", "12345", [
        { appId: 620, launchOptions: "gamemoderun %command%" },
      ]),
    command: "save_launch_options_bulk",
    args: {
      steamRoot: "/steam",
      accountId: "12345",
      entries: [{ appId: 620, launchOptions: "gamemoderun %command%" }],
    },
    expected: "written",
  },
];

const settingsIpcCases: IpcCase[] = [
  {
    method: "load",
    call: () => ports.settings.load(),
    command: "load_app_settings",
    expected: '{"language":"de"}',
  },
  {
    method: "save",
    call: () => ports.settings.save('{"language":"en"}'),
    command: "save_app_settings",
    args: { value: '{"language":"en"}' },
  },
];

async function assertIpcCase({ call, command, args, expected }: IpcCase): Promise<void> {
  if (expected !== undefined) mockInvoke.mockResolvedValueOnce(expected);
  const result = await call();

  expect(mockInvoke).toHaveBeenCalledTimes(1);
  if (expected !== undefined) expect(result).toEqual(expected);
  if (args === undefined) {
    expect(mockInvoke).toHaveBeenCalledExactlyOnceWith(command);
    return;
  }
  expect(mockInvoke).toHaveBeenCalledExactlyOnceWith(command, args);
}

describe("System-Ports der UI", () => {
  it.each(ipcCases)("$method ruft $command über ports.system", assertIpcCase);

  it("appVersion kommt aus der app-version des backends", async () => {
    await expect(ports.system.appVersion()).resolves.toBe("0.11.5");
    expect(mockGetVersion).toHaveBeenCalledTimes(1);
  });
});

describe("Settings-Ports der UI", () => {
  it.each(settingsIpcCases)("$method ruft $command über ports.settings", assertIpcCase);
});

describe("Wire-Validierung von readConfigBackupValues", () => {
  it.each([
    null,
    "kaputt",
    { kind: "other" },
    { kind: "config", globalDefault: 42, compatMappings: {} },
    { kind: "config", globalDefault: null, compatMappings: { "0620": "GE-Proton9-27" } },
    { kind: "config", globalDefault: null, compatMappings: { "620": 123 } },
    { kind: "localconfig", accountId: "0123", launchOptions: {} },
    { kind: "localconfig", accountId: "", launchOptions: {} },
    { kind: "localconfig", accountId: "12345", launchOptions: { "620abc": "-novid" } },
    { kind: "localconfig", accountId: "12345", launchOptions: { "620": null } },
  ])("lehnt ungültiges Wire-Format (%j) mit ProtiumError ab", async (raw) => {
    mockInvoke.mockResolvedValueOnce(raw);
    await expect(
      ports.system.readConfigBackupValues("config-620-1700000000.vdf"),
    ).rejects.toMatchObject({ kind: "unreadable", code: "unreadable" });
  });
});
