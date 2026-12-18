import { describe, expect, it } from "vitest";
import { buildBackupDiff } from "../../src/core/backupDiff.js";
import type { ConfigBackupValues } from "../../src/core/ports.js";
import { customTool, game, scanResult } from "../support/factories";

const configValues = (
  overrides: Partial<Extract<ConfigBackupValues, { kind: "config" }>> = {},
): ConfigBackupValues => ({
  kind: "config",
  globalDefault: null,
  compatMappings: {},
  ...overrides,
});

const localconfigValues = (
  overrides: Partial<Extract<ConfigBackupValues, { kind: "localconfig" }>> = {},
): ConfigBackupValues => ({
  kind: "localconfig",
  accountId: "113451388",
  launchOptions: {},
  ...overrides,
});

describe("buildBackupDiff (compat)", () => {
  it("liefert nur abweichende Mappings: geändert, entfernt und neu", () => {
    const scan = scanResult({
      defaultCompatTool: "proton_experimental",
      compatToolsInstalled: [customTool("GE-Proton9-27"), customTool("GE-Proton9-28")],
      builtinProtonsInstalled: [
        { internalName: "proton_experimental", displayName: "Proton Experimental" },
      ],
      games: [
        // 620: explizit GE-Proton9-27, Backup will GE-Proton9-28 → geändert
        game({
          appId: 620,
          name: "Portal 2",
          compatTool: "GE-Proton9-27",
          compatToolSource: "explicit",
        }),
        // 730: explizit GE-Proton9-27, Backup hat kein Mapping → entfernen
        game({
          appId: 730,
          name: "CS2",
          compatTool: "GE-Proton9-27",
          compatToolSource: "explicit",
        }),
        // 892: Standard-Source, Backup will GE-Proton9-27 → neu setzen
        game({ appId: 892, name: "Slay the Spire", compatToolSource: "default" }),
        // 400: Standard-Source, Backup will Standard → kein Eintrag
        game({ appId: 400, name: "Unchanged", compatToolSource: "default" }),
      ],
    });
    const values = configValues({
      globalDefault: "proton_experimental",
      compatMappings: { "620": "GE-Proton9-28", "892": "GE-Proton9-27", "400": "default" },
    });

    const diff = buildBackupDiff(values, scan);

    expect(diff.accountMismatch).toBe(false);
    expect(diff.configUnavailable).toBe(false);
    expect(diff.globalDefault).toEqual({
      currentValue: "proton_experimental",
      backupValue: "proton_experimental",
      changed: false,
      toolMissing: false,
    });
    expect(diff.rows).toEqual([
      {
        appId: 620,
        name: "Portal 2",
        currentValue: "GE-Proton9-27",
        backupValue: "GE-Proton9-28",
        unknownApp: false,
        toolMissing: false,
      },
      {
        appId: 730,
        name: "CS2",
        currentValue: "GE-Proton9-27",
        backupValue: "default",
        unknownApp: false,
        toolMissing: false,
      },
      {
        appId: 892,
        name: "Slay the Spire",
        currentValue: "default",
        backupValue: "GE-Proton9-27",
        unknownApp: false,
        toolMissing: false,
      },
    ]);
  });

  it("meldet geänderten und entfernten globalen Standard", () => {
    const scan = scanResult({ defaultCompatTool: "proton_experimental" });
    const changed = buildBackupDiff(configValues({ globalDefault: "GE-Proton9-27" }), scan);
    expect(changed.globalDefault).toEqual({
      currentValue: "proton_experimental",
      backupValue: "GE-Proton9-27",
      changed: true,
      toolMissing: true,
    });

    const removed = buildBackupDiff(configValues({ globalDefault: null }), scan);
    expect(removed.globalDefault).toEqual({
      currentValue: "proton_experimental",
      backupValue: null,
      changed: true,
      toolMissing: false,
    });
  });

  it("markiert fehlendes Tool auch am globalen Standard und normalisiert leere Backup-Werte", () => {
    const scan = scanResult({
      defaultCompatTool: null,
      compatToolsInstalled: [customTool("GE-Proton9-27")],
      games: [game({ appId: 620, compatTool: "default", compatToolSource: "default" })],
    });
    const missingGlobal = buildBackupDiff(configValues({ globalDefault: "GE-Geloescht" }), scan);
    expect(missingGlobal.globalDefault).toEqual({
      currentValue: null,
      backupValue: "GE-Geloescht",
      changed: true,
      toolMissing: true,
    });

    const emptyValues = buildBackupDiff(
      configValues({ globalDefault: "   ", compatMappings: { "620": "" } }),
      scan,
    );
    expect(emptyValues.globalDefault).toEqual({
      currentValue: null,
      backupValue: null,
      changed: false,
      toolMissing: false,
    });
    expect(emptyValues.rows).toEqual([]);
  });

  it("filtert nicht-kanonische oder zu große App-Keys aus dem Backup-Objekt", () => {
    const scan = scanResult({
      steamUserId: "113451388",
      games: [
        game({
          appId: 620,
          name: "Portal 2",
          compatTool: "GE-Proton9-27",
          compatToolSource: "explicit",
          launchOptions: "-novid",
        }),
      ],
    });
    const compatDiff = buildBackupDiff(
      configValues({
        compatMappings: {
          "620abc": "GE-Proton9-28",
          "0620": "GE-Proton9-28",
          "9999999999999": "GE-Proton9-28",
          "620": "GE-Proton9-27",
        },
      }),
      scan,
    );
    expect(compatDiff.rows).toEqual([]);

    const launchDiff = buildBackupDiff(
      localconfigValues({
        launchOptions: {
          "620abc": "-dx11",
          "0620": "-dx11",
          "9999999999999": "-dx11",
          "620": "-novid",
        },
      }),
      scan,
    );
    expect(launchDiff.rows).toEqual([]);
  });

  it("sperrt Diff mit configUnavailable bei unklarem compatConfigStatus oder launchConfigStatus", () => {
    const compatUnavailable = buildBackupDiff(
      configValues({ compatMappings: { "620": "GE-Proton9-27" } }),
      scanResult({ compatConfigStatus: "unreadable" }),
    );
    expect(compatUnavailable).toEqual({
      rows: [],
      globalDefault: null,
      accountMismatch: false,
      configUnavailable: true,
    });

    for (const status of ["unreadable", "ambiguous", "missing"] as const) {
      const launchUnavailable = buildBackupDiff(
        localconfigValues({ launchOptions: { "620": "-novid" } }),
        scanResult({ steamUserId: "113451388", launchConfigStatus: status }),
      );
      expect(launchUnavailable).toEqual({
        rows: [],
        globalDefault: null,
        accountMismatch: false,
        configUnavailable: true,
      });
    }
  });

  it("markiert unbekannte Apps und fehlende Tools je Zeile", () => {
    const scan = scanResult({
      compatToolsInstalled: [customTool("GE-Proton9-27")],
      builtinProtonsInstalled: [
        { internalName: "proton_experimental", displayName: "Experimental" },
      ],
      games: [],
    });
    const values = configValues({
      compatMappings: {
        "620": "GE-Proton9-27",
        "730": "proton_experimental",
        "941": "GE-Geloescht-1",
      },
    });

    const diff = buildBackupDiff(values, scan);

    expect(diff.rows.map((row) => [row.appId, row.unknownApp, row.toolMissing])).toEqual([
      [620, true, false],
      [730, true, false],
      [941, true, true],
    ]);
  });

  it("markiert unbrauchbare compat-tools (steamUsable: false) als toolMissing", () => {
    const unusable = { ...customTool("no-vdf"), steamUsable: false };
    const scan = scanResult({ compatToolsInstalled: [unusable] });
    const diff = buildBackupDiff(
      configValues({ globalDefault: "no-vdf", compatMappings: { "620": "no-vdf" } }),
      scan,
    );

    expect(diff.globalDefault?.toolMissing).toBe(true);
    expect(diff.rows[0]?.toolMissing).toBe(true);
  });

  it("kennt jede Zeile nach AppID aufsteigend sortiert", () => {
    const diff = buildBackupDiff(
      configValues({ compatMappings: { "730": "GE-Proton9-27", "620": "GE-Proton9-27" } }),
      scanResult(),
    );
    expect(diff.rows.map((row) => row.appId)).toEqual([620, 730]);
  });
});

describe("buildBackupDiff (launch)", () => {
  it("liefert nur abweichende Startoptionen: geändert, entfernt und neu", () => {
    const scan = scanResult({
      steamUserId: "113451388",
      games: [
        // 620: aktuell "-novid", Backup "%command%" → geändert
        game({ appId: 620, name: "Portal 2", launchOptions: "-novid" }),
        // 730: aktuell "-vulkan", Backup ohne Eintrag → entfernen
        game({ appId: 730, name: "CS2", launchOptions: "-vulkan" }),
        // 892: keine aktuellen Optionen, Backup "-dx9" → neu
        game({ appId: 892, name: "Slay the Spire" }),
        // 400: identisch → kein Eintrag
        game({ appId: 400, name: "Unchanged", launchOptions: "-same" }),
      ],
    });
    const values = localconfigValues({
      launchOptions: { "620": "%command%", "892": "-dx9", "400": "-same" },
    });

    const diff = buildBackupDiff(values, scan);

    expect(diff.accountMismatch).toBe(false);
    expect(diff.configUnavailable).toBe(false);
    expect(diff.globalDefault).toBeNull();
    expect(diff.rows).toEqual([
      {
        appId: 620,
        name: "Portal 2",
        currentValue: "-novid",
        backupValue: "%command%",
        unknownApp: false,
        toolMissing: false,
      },
      {
        appId: 730,
        name: "CS2",
        currentValue: "-vulkan",
        backupValue: "",
        unknownApp: false,
        toolMissing: false,
      },
      {
        appId: 892,
        name: "Slay the Spire",
        currentValue: "",
        backupValue: "-dx9",
        unknownApp: false,
        toolMissing: false,
      },
    ]);
  });
});

describe("buildBackupDiff (Account-Match, C-3)", () => {
  it("blockt ein localconfig-Backup eines fremden Accounts vollständig", () => {
    const diff = buildBackupDiff(
      localconfigValues({ accountId: "999" }),
      scanResult({ steamUserId: "113451388" }),
    );
    expect(diff.accountMismatch).toBe(true);
    expect(diff.rows).toEqual([]);
    expect(diff.globalDefault).toBeNull();
  });

  it("blockt ein localconfig-Backup, wenn der Scan keinen Account kennt", () => {
    const diff = buildBackupDiff(localconfigValues(), scanResult({ steamUserId: null }));
    expect(diff.accountMismatch).toBe(true);
    expect(diff.rows).toEqual([]);
  });

  it("blockt leere oder nicht-kanonische Account-IDs auch bei identischem String", () => {
    for (const badId of ["", "   ", "0", "0123"]) {
      const diff = buildBackupDiff(
        localconfigValues({ accountId: badId }),
        scanResult({ steamUserId: badId }),
      );
      expect(diff.accountMismatch).toBe(true);
      expect(diff.rows).toEqual([]);
    }
  });

  it("lässt ein localconfig-Backup des aktuellen Accounts durch", () => {
    const diff = buildBackupDiff(
      localconfigValues({ launchOptions: { "620": "-novid" } }),
      scanResult({ steamUserId: "113451388" }),
    );
    expect(diff.accountMismatch).toBe(false);
    expect(diff.rows).toHaveLength(1);
  });
});
