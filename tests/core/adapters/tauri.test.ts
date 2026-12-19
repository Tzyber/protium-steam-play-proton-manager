import { beforeEach, describe, expect, it, vi } from "vitest";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/plugin-fs", () => ({
  BaseDirectory: {},
  exists: vi.fn(),
  mkdir: vi.fn(),
  readTextFile: vi.fn(),
  writeTextFile: vi.fn(),
}));

import { invoke } from "@tauri-apps/api/core";
import { exists as fsExists, mkdir, readTextFile, writeTextFile } from "@tauri-apps/plugin-fs";
import {
  parseConfigBackupValues,
  parseEnvironmentSnapshot,
  tauriPorts,
} from "../../../src/core/adapters/tauri";
import { ProtiumError } from "../../../src/core/errors";
import { deriveScanCoverage } from "../../../src/core/scan/coverage";
import { scanResult } from "../../support/factories";

// S-02: kein webview-fetch mehr; url und etag gehen an den rust-command.
describe("http.get", () => {
  it("ruft http_get mit url und ifNoneMatch auf und bildet die antwort ab", async () => {
    vi.mocked(invoke).mockClear();
    vi.mocked(invoke).mockResolvedValueOnce({ status: 200, text: "{}", etag: 'W/"v2"' });

    const res = await tauriPorts.http.get("https://example.com", { ifNoneMatch: 'W/"v1"' });

    expect(invoke).toHaveBeenCalledExactlyOnceWith("http_get", {
      url: "https://example.com",
      ifNoneMatch: 'W/"v1"',
    });
    expect(res).toEqual({ status: 200, ok: true, text: "{}", headers: { etag: 'W/"v2"' } });
  });

  it("304 ist nicht ok, ohne etag bleiben die header leer", async () => {
    vi.mocked(invoke).mockClear();
    vi.mocked(invoke).mockResolvedValueOnce({ status: 304, text: "", etag: null });

    const res = await tauriPorts.http.get("https://example.com");

    expect(invoke).toHaveBeenCalledExactlyOnceWith("http_get", {
      url: "https://example.com",
      ifNoneMatch: null,
    });
    expect(res).toEqual({ status: 304, ok: false, text: "", headers: {} });
  });

  it("reicht ipc-fehler durch", async () => {
    vi.mocked(invoke).mockRejectedValueOnce("unavailable: timeout");
    await expect(tauriPorts.http.get("https://example.com")).rejects.toBe("unavailable: timeout");
  });
});

describe("GE-Installation IPC", () => {
  it.each(["de", "en"] as const)("reicht locale %s an install_ge_proton weiter", async (locale) => {
    vi.mocked(invoke).mockClear();
    vi.mocked(invoke).mockResolvedValueOnce("verified");
    const params = {
      steamRoot: "/steam",
      releaseTag: "GE-Proton10-12",
      downloadUrl: "https://github.com/GloriousEggroll/proton-ge-custom/x.tar.gz",
      downloadId: "dl-1",
      locale,
    };

    await expect(tauriPorts.system.installGeProton(params)).resolves.toBe("verified");
    expect(invoke).toHaveBeenCalledExactlyOnceWith("install_ge_proton", params);
  });
});

describe("Papierkorb-Listing IPC", () => {
  it("reicht das wire-listing unverändert durch", async () => {
    vi.mocked(invoke).mockClear();
    const listing = {
      dir: "/lib/steamapps/.protium-trash",
      present: true,
      entries: [{ name: "compatdata_620_1000", isDirectory: true, isSymlink: false }],
    };
    vi.mocked(invoke).mockResolvedValueOnce(listing);

    // identität statt gleichheit: kein inline gemappter wire-typ mehr (FR-4).
    await expect(tauriPorts.system.listTrashEntries("/lib")).resolves.toBe(listing);
    expect(invoke).toHaveBeenCalledExactlyOnceWith("list_trash_entries", { library: "/lib" });
  });

  it("leitet cancelDelete an den Rust-Command cancel_delete weiter (S-10)", async () => {
    vi.mocked(invoke).mockClear();
    vi.mocked(invoke).mockResolvedValueOnce(undefined);

    await expect(tauriPorts.system.cancelDelete("tok-1")).resolves.toBeUndefined();
    expect(invoke).toHaveBeenCalledExactlyOnceWith("cancel_delete", { token: "tok-1" });
  });
});

describe("cache-Dateiname (K-03)", () => {
  beforeEach(() => {
    vi.mocked(mkdir).mockReset();
    vi.mocked(mkdir).mockResolvedValue(undefined);
    vi.mocked(fsExists).mockReset();
    vi.mocked(readTextFile).mockReset();
    vi.mocked(writeTextFile).mockReset();
  });

  it("legt kollidierende Schlüssel in getrennte Dateien und liest sie zurück", async () => {
    // "protondb:1" und "protondb_1" sanitisierten früher auf denselben Namen.
    const files = new Map<string, string>();
    vi.mocked(fsExists).mockImplementation(async (path) => files.has(String(path)));
    vi.mocked(writeTextFile).mockImplementation(async (path, data) => {
      files.set(String(path), String(data));
    });
    vi.mocked(readTextFile).mockImplementation(async (path) => {
      const value = files.get(String(path));
      if (value === undefined) throw new Error("not found");
      return value;
    });

    await tauriPorts.cache.set("protondb:1", "A");
    await tauriPorts.cache.set("protondb_1", "B");

    expect([...files.keys()]).toHaveLength(2);
    expect(await tauriPorts.cache.get("protondb:1")).toBe("A");
    expect(await tauriPorts.cache.get("protondb_1")).toBe("B");
  });

  it("behandelt einen unbekannten (alten) Dateinamen als Miss statt Fehler", async () => {
    vi.mocked(fsExists).mockResolvedValue(false);

    await expect(tauriPorts.cache.get("protondb:1")).resolves.toBeNull();
    await expect(tauriPorts.cache.set("protondb:1", "A")).resolves.toBeUndefined();
  });
});

function snapshot(overrides: Record<string, unknown> = {}): Record<string, unknown> {
  return {
    generation: 3,
    steamRoot: "/steam",
    libraries: ["/steam", "/games"],
    unavailableLibraries: [],
    systemCompatDirs: ["/usr/share/steam/compatibilitytools.d"],
    unavailableSystemCompatDirs: [],
    ...overrides,
  };
}

/** snapshot ohne das feld `unavailableLibraries` (versionsversatz). */
function withoutUnavailableLibraries(value: unknown): Record<string, unknown> {
  const raw = snapshot({ unavailableLibraries: value });
  if (value === undefined) delete raw.unavailableLibraries;
  return raw;
}

/** genau ein Sentinel auf der wurzel: er meint den ganzen scan, nicht eine
 *  einzelne library (fail-closed, INV-2). */
const SENTINEL = { path: "/steam", reason: "unverified" };

function expectInvalidSnapshot(raw: unknown): void {
  try {
    parseEnvironmentSnapshot(raw);
  } catch (error) {
    expect(error).toBeInstanceOf(ProtiumError);
    expect(error).toMatchObject({ kind: "unreadable", code: "invalid-environment-snapshot" });
    return;
  }
  throw new Error("parser hat einen ungültigen environment-snapshot akzeptiert");
}

describe("parseEnvironmentSnapshot", () => {
  it("reicht einen gültigen snapshot unverändert weiter", () => {
    expect(
      parseEnvironmentSnapshot(
        snapshot({ unavailableLibraries: [{ path: "/mnt/fehlt", reason: "path-missing" }] }),
      ),
    ).toEqual({
      generation: 3,
      steamRoot: "/steam",
      libraries: ["/steam", "/games"],
      unavailableLibraries: [{ path: "/mnt/fehlt", reason: "path-missing" }],
      systemCompatDirs: ["/usr/share/steam/compatibilitytools.d"],
      unavailableSystemCompatDirs: [],
    });
  });

  it.each([undefined, null, "fehlt", {}, 7] as const)(
    "ersetzt fehlende/nicht-array unavailableLibraries (%j) durch genau einen Sentinel",
    (value) => {
      const parsed = parseEnvironmentSnapshot(withoutUnavailableLibraries(value));

      expect(parsed.unavailableLibraries).toEqual([SENTINEL]);
    },
  );

  it.each([
    [{ path: 42, reason: "path-missing" }],
    [{ reason: "read-failed" }],
    [{ path: "", reason: "read-failed" }],
    [{ path: "   ", reason: "read-failed" }],
    [null],
    ["/mnt/fehlt"],
    [["/mnt/fehlt"]],
  ])("ersetzt einen kaputten eintrag (%j) durch genau einen Sentinel", (entry) => {
    const parsed = parseEnvironmentSnapshot(
      snapshot({ unavailableLibraries: [{ path: "/mnt/gut", reason: "read-failed" }, entry] }),
    );

    expect(parsed.unavailableLibraries).toEqual([SENTINEL]);
  });

  it.each(["", "   "] as const)(
    "fällt bei einzelnem leeren oder Whitespace-Pfad (%j) auf den Sentinel zurück (keine Phantom-Library)",
    (path) => {
      const parsed = parseEnvironmentSnapshot(
        snapshot({ unavailableLibraries: [{ path, reason: "read-failed" }] }),
      );

      expect(parsed.unavailableLibraries).toEqual([SENTINEL]);

      const coverage = deriveScanCoverage(
        scanResult({
          steamRoot: parsed.steamRoot,
          libraries: parsed.libraries,
          skippedLibraries: parsed.unavailableLibraries,
        }),
      );
      expect(coverage.state).toBe("incomplete");
      expect(coverage.libraries).toEqual({ total: 2, read: 1, unavailable: 1 });
    },
  );

  it.each(["bogus", undefined, 7])(
    "normalisiert einen unbekannten reason (%j) zu unverified",
    (reason) => {
      const parsed = parseEnvironmentSnapshot(
        snapshot({ unavailableLibraries: [{ path: "/mnt/fremd", reason }] }),
      );

      expect(parsed.unavailableLibraries).toEqual([{ path: "/mnt/fremd", reason: "unverified" }]);
    },
  );

  it.each([null, "snapshot", 3, true])("wirft bei einem rohwert ohne record (%j)", (raw) => {
    expectInvalidSnapshot(raw);
  });

  it("wirft bei einem array als rohwert", () => {
    expectInvalidSnapshot([]);
  });

  it.each(["", 42, null, undefined])("wirft bei ungültigem steamRoot (%j)", (steamRoot) => {
    expectInvalidSnapshot(snapshot({ steamRoot }));
  });

  it.each([undefined, "/steam", 7, { 0: "/steam" }])(
    "wirft bei ungültigen libraries (%j)",
    (libraries) => {
      expectInvalidSnapshot(snapshot({ libraries }));
    },
  );

  it("wirft bei fremden library-elementen statt sie zu filtern (C8)", () => {
    expectInvalidSnapshot(snapshot({ libraries: ["/steam", 42, null] }));
  });

  it.each([undefined, -1, 1.5, "3"])("wirft bei ungültiger generation (%j)", (generation) => {
    expectInvalidSnapshot(snapshot({ generation }));
  });

  it("behält generation 0: die INV-7-prüfung bleibt in scanLocal", () => {
    expect(parseEnvironmentSnapshot(snapshot({ generation: 0 })).generation).toBe(0);
  });

  it("wirft bei fremden elementen in systemCompatDirs fail-closed (C8)", () => {
    expectInvalidSnapshot(snapshot({ systemCompatDirs: ["/a", 42, null, "/b"] }));
  });

  it.each([undefined, "/a", 7, {}])(
    "wirft bei ungültigen systemCompatDirs (%j) fail-closed (C8)",
    (systemCompatDirs) => {
      expectInvalidSnapshot(snapshot({ systemCompatDirs }));
    },
  );

  it("übernimmt gültige unavailableSystemCompatDirs und lehnt defekte einträge fail-closed ab", () => {
    const valid = [
      { path: "/usr/local/share/steam/compatibilitytools.d", code: "symlink-rejected" },
    ];
    const parsed = parseEnvironmentSnapshot(snapshot({ unavailableSystemCompatDirs: valid }));
    expect(parsed.unavailableSystemCompatDirs).toEqual(valid);

    for (const bad of [
      null,
      "/usr/local",
      42,
      {},
      [null],
      [{ path: 42, code: "symlink-rejected" }],
      [{ path: "", code: "symlink-rejected" }],
      [{ path: "/usr/local/share/steam/compatibilitytools.d" }],
      [{ path: "/usr/local/share/steam/compatibilitytools.d", code: "" }],
    ]) {
      expectInvalidSnapshot(snapshot({ unavailableSystemCompatDirs: bad }));
    }
  });

  it("wirft bei fehlendem unavailableSystemCompatDirs feld wie bei systemCompatDirs", () => {
    const raw = snapshot();
    delete raw.unavailableSystemCompatDirs;

    // das rust-feld ist Pflicht: ein fehlendes array ist kein leerer wert,
    // sondern ein unbelegter snapshot.
    expectInvalidSnapshot(raw);
  });
});

describe("discoverSteamEnvironment IPC", () => {
  it("validiert die backend-antwort am wire", async () => {
    vi.mocked(invoke).mockClear();
    vi.mocked(invoke).mockResolvedValueOnce({
      generation: 1,
      steamRoot: "",
      libraries: [],
      systemCompatDirs: [],
      unavailableSystemCompatDirs: [],
    });

    await expect(tauriPorts.system.discoverSteamEnvironment()).rejects.toMatchObject({
      kind: "unreadable",
      code: "invalid-environment-snapshot",
    });
    expect(invoke).toHaveBeenCalledExactlyOnceWith("discover_steam_environment");
  });

  it("liefert den geparsten snapshot mit sentinel für ein fehlendes feld", async () => {
    vi.mocked(invoke).mockClear();
    vi.mocked(invoke).mockResolvedValueOnce({
      generation: 1,
      steamRoot: "/steam",
      libraries: ["/steam"],
      systemCompatDirs: [],
      unavailableSystemCompatDirs: [],
    });

    await expect(tauriPorts.system.discoverSteamEnvironment()).resolves.toEqual({
      generation: 1,
      steamRoot: "/steam",
      libraries: ["/steam"],
      unavailableLibraries: [SENTINEL],
      systemCompatDirs: [],
      unavailableSystemCompatDirs: [],
    });
  });
});

describe("parseConfigBackupValues", () => {
  // die kanonizität der AppID-keys gilt für beide varianten; ein key mit
  // führender null würde sonst als gültige ID durchgehen.
  it.each([
    { kind: "config", globalDefault: null, compatMappings: { "0620": "x" } },
    { kind: "localconfig", accountId: "113451388", launchOptions: { "0620": "x" } },
  ])("lehnt einen nicht-kanonischen AppID-Key fail-closed ab (%j)", (raw) => {
    expect(() => parseConfigBackupValues(raw)).toThrow("invalid config backup values");
  });

  it("nimmt den kanonischen AppID-Key unverändert an", () => {
    expect(
      parseConfigBackupValues({
        kind: "config",
        globalDefault: null,
        compatMappings: { "620": "x" },
      }),
    ).toEqual({ kind: "config", globalDefault: null, compatMappings: { "620": "x" } });
  });
});

describe("Settings IPC", () => {
  beforeEach(() => {
    vi.mocked(invoke).mockReset();
  });

  it("liefert null wenn das backend keine settings-datei findet", async () => {
    vi.mocked(invoke).mockResolvedValueOnce(null);

    await expect(tauriPorts.settings.load()).resolves.toBeNull();
    expect(invoke).toHaveBeenCalledExactlyOnceWith("load_app_settings");
  });

  it("reicht gespeicherten string aus load_app_settings unverändert zurück", async () => {
    const payload = '{"language":"en","view":"proton","sortKey":"name","sortDir":"asc"}';
    vi.mocked(invoke).mockResolvedValueOnce(payload);

    await expect(tauriPorts.settings.load()).resolves.toBe(payload);
    expect(invoke).toHaveBeenCalledExactlyOnceWith("load_app_settings");
  });

  it("sendet value an save_app_settings und liefert undefined", async () => {
    const payload = '{"language":"de","view":"library","sortKey":"size","sortDir":"desc"}';
    vi.mocked(invoke).mockResolvedValueOnce(undefined);

    await expect(tauriPorts.settings.save(payload)).resolves.toBeUndefined();
    expect(invoke).toHaveBeenCalledExactlyOnceWith("save_app_settings", { value: payload });
  });

  it("rundet save und load über beide commands ohne verlust", async () => {
    let stored: string | null = null;
    vi.mocked(invoke).mockImplementation(async (command, args) => {
      if (command === "save_app_settings") {
        stored =
          typeof args === "object" &&
          args !== null &&
          "value" in args &&
          typeof args.value === "string"
            ? args.value
            : null;
        return undefined;
      }
      if (command === "load_app_settings") return stored;
      throw new Error(`unexpected command: ${command}`);
    });

    const payload = '{"language":"en","view":"cleanup","sortKey":"tier","sortDir":"asc"}';
    await expect(tauriPorts.settings.load()).resolves.toBeNull();
    await expect(tauriPorts.settings.save(payload)).resolves.toBeUndefined();
    await expect(tauriPorts.settings.load()).resolves.toBe(payload);
  });

  it("reicht ipc-fehler aus load_app_settings durch", async () => {
    vi.mocked(invoke).mockRejectedValueOnce("UNREADABLE: permission denied");

    await expect(tauriPorts.settings.load()).rejects.toBe("UNREADABLE: permission denied");
  });

  it("reicht ipc-fehler aus save_app_settings durch", async () => {
    vi.mocked(invoke).mockRejectedValueOnce("SIZE_LIMIT: app settings exceeds limit");

    await expect(tauriPorts.settings.save("{}")).rejects.toBe(
      "SIZE_LIMIT: app settings exceeds limit",
    );
  });
});
