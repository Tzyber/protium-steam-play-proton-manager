import { describe, expect, it } from "vitest";
import type { IncompleteDeletion, OrphanUnreadable } from "../../src/core/cleanup.js";
import {
  cleanupBlockedFlags,
  cleanupTurn,
  collectInstalledAppIds,
  hasUnreadableOrphanType,
  mergeOrphanUnreadable,
  resolveOrphanBlockReason,
  scanBlockers,
  unansweredPathMissingLibs,
} from "../../src/core/cleanupGate.js";
import type { ShortcutResult } from "../../src/core/shortcuts.js";
import type { TrashLibraryStatus } from "../../src/core/trash.js";
import type { ScanResult } from "../../src/core/types.js";
import { game as makeGame, scanResult } from "../support/factories";

const emptyBlockedFacts = {
  orphanScanError: null as string | null,
  blockedBySkipped: false,
  pathMissingLibs: [] as string[],
  incompleteDeletionsUnreadable: [] as string[],
  shortcutUnreadable: false,
  orphanUnreadable: [] as OrphanUnreadable[],
  incompleteDeletions: [] as { type: IncompleteDeletion["type"] }[],
  trashScanError: null as string | null,
  trashUnknown: [] as string[],
  trashLibraries: [] as TrashLibraryStatus[],
};

describe("scanBlockers", () => {
  it("liefert null bei verletztem scan-vertrag (fail-closed)", () => {
    const missingSafety = scanResult();
    Reflect.deleteProperty(missingSafety, "cleanupUnsafeLibraries");
    expect(scanBlockers(missingSafety)).toBeNull();

    const badSafety = scanResult();
    (badSafety as { cleanupUnsafeLibraries: unknown }).cleanupUnsafeLibraries = ["/ok", 42];
    expect(scanBlockers(badSafety)).toBeNull();

    const badBlocked = scanResult();
    (badBlocked as { blockedAppIds: unknown }).blockedAppIds = ["1628350", 0];
    expect(scanBlockers(badBlocked)).toBeNull();
  });

  it("liefert blockier-pfade aus skipped und cleanupUnsafeLibraries, lässt path-missing aus", () => {
    const result = scanResult({
      skippedLibraries: [
        { path: "/gone", reason: "path-missing" },
        { path: "/scope", reason: "scope-failed" },
        { path: "/read", reason: "read-failed" },
      ],
      cleanupUnsafeLibraries: ["/unsafe"],
    });
    expect(scanBlockers(result)).toEqual(["/scope", "/read", "/unsafe"]);
  });
});

describe("unansweredPathMissingLibs", () => {
  it("filtert unbeantwortete path-missing-bibliotheken heraus", () => {
    expect(
      unansweredPathMissingLibs(
        [
          { path: "/gone/a", reason: "path-missing" },
          { path: "/gone/b", reason: "path-missing" },
          { path: "/scope", reason: "scope-failed" },
        ],
        ["/gone/a"],
      ),
    ).toEqual(["/gone/b"]);
  });
});

describe("resolveOrphanBlockReason", () => {
  const base = {
    orphanUnreadable: [] as OrphanUnreadable[],
    incompleteDeletionsUnreadable: [] as string[],
    incompleteDeletions: [] as { type: IncompleteDeletion["type"] }[],
    orphanScanError: null as string | null,
  };

  it("wählt den konkretesten grund nach M1-reihenfolge", () => {
    expect(
      resolveOrphanBlockReason(
        {
          orphanUnreadable: [
            { path: "/lib/compatdata", type: "compatdata" },
            { path: "/lib/shadercache", type: "shadercache" },
          ],
          incompleteDeletionsUnreadable: ["/claim-parent"],
          incompleteDeletions: [{ type: "compatdata" }],
          orphanScanError: "scan fail",
        },
        ["compatdata"],
      ),
    ).toEqual({ kind: "unreadable-dirs", paths: ["/lib/compatdata"] });

    expect(
      resolveOrphanBlockReason(
        {
          ...base,
          incompleteDeletionsUnreadable: ["/claim-parent"],
          incompleteDeletions: [{ type: "compatdata" }],
          orphanScanError: "scan fail",
        },
        ["compatdata"],
      ),
    ).toEqual({ kind: "claims-unreadable", paths: ["/claim-parent"] });

    expect(
      resolveOrphanBlockReason(
        {
          ...base,
          incompleteDeletions: [{ type: "compatdata" }],
          orphanScanError: "scan fail",
        },
        ["compatdata"],
      ),
    ).toEqual({ kind: "incomplete-deletions" });

    expect(
      resolveOrphanBlockReason(
        {
          ...base,
          incompleteDeletions: [{ type: "shadercache" }],
          orphanScanError: "scan fail",
        },
        ["compatdata"],
      ),
    ).toEqual({ kind: "scan-error" });

    expect(resolveOrphanBlockReason(base, ["compatdata"])).toBeNull();
  });
});

describe("isCurrentForScan (über cleanupTurn)", () => {
  it("gilt bei eigener generation sowie gültigem done- und idle-scan-stand", () => {
    const done = cleanupTurn(
      { status: "done", result: { ok: true }, scanGeneration: 4 },
      1,
      () => 1,
    );
    expect(done.result).toEqual({ ok: true });
    expect(done.isCurrent()).toBe(true);

    const idle = cleanupTurn(
      { status: "idle", result: { ok: true }, scanGeneration: 4 },
      1,
      () => 1,
    );
    expect(idle.result).toEqual({ ok: true });
    expect(idle.isCurrent()).toBe(true);
  });

  it("verwirft eine alte antwort nach library-rescan oder neuer eigener generation", () => {
    const rescanned = { status: "done", result: null, scanGeneration: 4 };
    const oldTurn = cleanupTurn(rescanned, 1, () => 1);
    rescanned.scanGeneration = 5;
    expect(oldTurn.isCurrent()).toBe(false);
    expect(
      cleanupTurn({ status: "done", result: null, scanGeneration: 4 }, 1, () => 2).isCurrent(),
    ).toBe(false);

    const scanning = cleanupTurn(
      { status: "scanning", result: { ok: true }, scanGeneration: 4 },
      1,
      () => 1,
    );
    expect(scanning.result).toBeNull();
    expect(scanning.isCurrent()).toBe(false);
  });

  it("hält die quell-generation beim look und liest die eigene generation erst in isCurrent", () => {
    const scanState = { status: "done", result: { ok: true }, scanGeneration: 3 };
    let currentGen = 1;
    const turn = cleanupTurn(scanState, 1, () => currentGen);
    expect(turn.result).toEqual({ ok: true });
    expect(turn.isCurrent()).toBe(true);
    scanState.scanGeneration = 4;
    expect(turn.isCurrent()).toBe(false);
    scanState.scanGeneration = 3;
    currentGen = 2;
    expect(turn.isCurrent()).toBe(false);
  });
});

describe("collectInstalledAppIds", () => {
  const result: ScanResult = scanResult({
    games: [makeGame({ appId: 1 }), makeGame({ appId: 2 })],
  });

  it("nimmt spiele und bei lesbaren shortcuts auch deren ids", () => {
    expect([...collectInstalledAppIds(result, { status: "none" })].sort()).toEqual([1, 2]);
    expect(
      [...collectInstalledAppIds(result, { status: "ok", ids: new Set([3641016077]) })].sort(),
    ).toEqual([1, 2, 3641016077]);
  });

  it("ergänzt bei unlesbaren shortcuts keine ids", () => {
    const shortcut: ShortcutResult = { status: "unreadable", paths: ["/x"] };
    expect([...collectInstalledAppIds(result, shortcut)].sort()).toEqual([1, 2]);
  });
});

describe("hasOrphanUnavailableBase (über cleanupBlockedFlags)", () => {
  it("sperrt bei keinem grund nicht", () => {
    expect(cleanupBlockedFlags(emptyBlockedFacts).base).toBe(false);
  });

  it("sperrt bei jedem einzelnen grund der orphan-basis", () => {
    const reasons = [
      { orphanScanError: "o" },
      { blockedBySkipped: true },
      { pathMissingLibs: ["/gone"] },
      { incompleteDeletionsUnreadable: ["/x"] },
    ];
    for (const reason of reasons) {
      expect(cleanupBlockedFlags({ ...emptyBlockedFacts, ...reason }).base).toBe(true);
    }
  });

  it("die unlesbaren orphan-ordner sind keine Basis, sondern typ-genau", () => {
    // Bewusste Grenze: ein unlesbares compatdata darf den shadercache nicht
    // sperren. Die Basis bleibt deshalb bei den bereichsübergreifenden Gründen.
    const state = {
      orphanUnreadable: [{ path: "/lib/steamapps/compatdata", type: "compatdata" as const }],
    };
    const flags = cleanupBlockedFlags({ ...emptyBlockedFacts, ...state });
    expect(flags.base).toBe(false);
    expect(flags.shader).toBe(false);
    expect(flags.prefix).toBe(true);
    expect(hasUnreadableOrphanType(state, "compatdata")).toBe(true);
    expect(hasUnreadableOrphanType(state, "shadercache")).toBe(false);
  });
});

describe("hasUnreadableOrphanType", () => {
  const state = {
    orphanUnreadable: [
      { path: "/lib/steamapps/compatdata", type: "compatdata" as const },
      { path: "/lib2/steamapps/shadercache", type: "shadercache" as const },
      { path: "/lib3/steamapps/compatdata", type: "compatdata" as const },
    ],
  };

  it("prüft genau den übergebenen bereich", () => {
    expect(hasUnreadableOrphanType(state, "compatdata")).toBe(true);
    expect(hasUnreadableOrphanType(state, "shadercache")).toBe(true);
  });

  it("sperrt einen bereich nicht ohne beleg", () => {
    const onlyShader = {
      orphanUnreadable: [{ path: "/lib/steamapps/shadercache", type: "shadercache" as const }],
    };
    expect(hasUnreadableOrphanType(onlyShader, "compatdata")).toBe(false);
    expect(hasUnreadableOrphanType({ orphanUnreadable: [] }, "compatdata")).toBe(false);
  });
});

describe("cleanupBlockedFlags", () => {
  const facts = emptyBlockedFacts;

  it("sperrt ohne grund nichts", () => {
    expect(cleanupBlockedFlags(facts)).toEqual({
      base: false,
      shader: false,
      prefix: false,
      trash: false,
      trashDelete: false,
      any: false,
    });
  });

  it("jeder basisgrund sperrt shader und prefix", () => {
    const reasons = [
      { orphanScanError: "scan unlesbar" },
      { blockedBySkipped: true },
      { pathMissingLibs: ["/gone"] },
    ];
    for (const reason of reasons) {
      const flags = cleanupBlockedFlags({ ...facts, ...reason });
      expect(flags.base).toBe(true);
      expect(flags.shader).toBe(true);
      expect(flags.prefix).toBe(true);
      expect(flags.any).toBe(true);
      // der papierkorb bleibt bei diesen gründen handlungsfähig
      expect(flags.trash).toBe(false);
      expect(flags.trashDelete).toBe(false);
    }
  });

  it("unlesbare claim-parents sperren basis, shader, prefix und papierkorb", () => {
    const flags = cleanupBlockedFlags({ ...facts, incompleteDeletionsUnreadable: ["/x"] });

    expect(flags).toEqual({
      base: true,
      shader: true,
      prefix: true,
      trash: true,
      trashDelete: true,
      any: true,
    });
  });

  it("die unlesbaren orphan-ordner sperren typ-genau, nicht die basis", () => {
    const shader = cleanupBlockedFlags({
      ...facts,
      orphanUnreadable: [{ path: "/lib/steamapps/shadercache", type: "shadercache" }],
    });
    expect(shader).toEqual({
      base: false,
      shader: true,
      prefix: false,
      trash: false,
      trashDelete: false,
      any: true,
    });

    const prefix = cleanupBlockedFlags({
      ...facts,
      orphanUnreadable: [{ path: "/lib/steamapps/compatdata", type: "compatdata" }],
    });
    expect(prefix).toEqual({
      base: false,
      shader: false,
      prefix: true,
      trash: false,
      trashDelete: false,
      any: true,
    });
  });

  it("der shortcut-lesefehler sperrt nur den prefix-bereich", () => {
    expect(cleanupBlockedFlags({ ...facts, shortcutUnreadable: true })).toEqual({
      base: false,
      shader: false,
      prefix: true,
      trash: false,
      trashDelete: false,
      any: true,
    });
  });

  it("liegengebliebene claims sperren typ-genau, nicht die basis", () => {
    expect(
      cleanupBlockedFlags({ ...facts, incompleteDeletions: [{ type: "shadercache" }] }),
    ).toEqual({
      base: false,
      shader: true,
      prefix: false,
      trash: false,
      trashDelete: false,
      any: true,
    });
    expect(
      cleanupBlockedFlags({ ...facts, incompleteDeletions: [{ type: "compatdata" }] }),
    ).toEqual({
      base: false,
      shader: false,
      prefix: true,
      trash: false,
      trashDelete: false,
      any: true,
    });
    expect(cleanupBlockedFlags({ ...facts, incompleteDeletions: [{ type: "trash" }] })).toEqual({
      base: false,
      shader: false,
      prefix: false,
      trash: true,
      trashDelete: true,
      any: true,
    });
    // compat-tool-reste sperren keinen der bereiche
    expect(
      cleanupBlockedFlags({ ...facts, incompleteDeletions: [{ type: "compat-tool" }] }),
    ).toEqual({
      base: false,
      shader: false,
      prefix: false,
      trash: false,
      trashDelete: false,
      any: false,
    });
  });

  it("der papierkorb sperrt nur sich selbst", () => {
    const reasons = [
      { facts: { trashScanError: "kaputt" }, trashDelete: true },
      { facts: { trashUnknown: ["/lib/unknown"] }, trashDelete: false },
      {
        facts: {
          trashLibraries: [
            { library: "/lib", dir: "/lib/trash", present: true, count: 0, error: "unreadable" },
          ],
        },
        trashDelete: true,
      },
    ];
    for (const reason of reasons) {
      expect(cleanupBlockedFlags({ ...facts, ...reason.facts })).toEqual({
        base: false,
        shader: false,
        prefix: false,
        trash: true,
        trashDelete: reason.trashDelete,
        any: true,
      });
    }

    // ein lesbarer, leerer papierkorb sperrt nicht
    expect(
      cleanupBlockedFlags({
        ...facts,
        trashLibraries: [{ library: "/lib", dir: "/lib/trash", present: false, count: 0 }],
      }).trash,
    ).toBe(false);
  });

  it("trashDelete sperrt ohne trashUnknown, aber mit jedem scan- und rest-beleg", () => {
    // ein unbekannter papierkorb-eintrag ist ein anzeigeproblem (er wird nicht
    // angeboten), kein beleg für einen unvollständigen scan: das löschen der
    // erkannten einträge bleibt möglich (FR-4).
    const unknown = cleanupBlockedFlags({ ...facts, trashUnknown: ["/lib/unknown"] });
    expect(unknown.trash).toBe(true);
    expect(unknown.trashDelete).toBe(false);

    const blocking = [
      { trashScanError: "papierkorb-scan fehlgeschlagen" },
      {
        trashLibraries: [
          { library: "/lib", dir: "/lib/trash", present: true, count: 0, error: "unreadable" },
        ],
      },
      { incompleteDeletionsUnreadable: ["/lib/steamapps"] },
      { incompleteDeletions: [{ type: "trash" as const }] },
    ];
    for (const reason of blocking) {
      const flags = cleanupBlockedFlags({ ...facts, ...reason });
      expect(flags.trash).toBe(true);
      expect(flags.trashDelete).toBe(true);
    }

    expect(cleanupBlockedFlags(facts).trashDelete).toBe(false);
  });
});

describe("mergeOrphanUnreadable", () => {
  const compat = { path: "/lib/steamapps/compatdata", type: "compatdata" as const };
  const shader = { path: "/lib/steamapps/shadercache", type: "shadercache" as const };

  it("führt die listen zusammen und dedupliziert nach pfad und typ", () => {
    expect(mergeOrphanUnreadable([compat], [compat, shader])).toEqual([compat, shader]);
    expect(mergeOrphanUnreadable([], [])).toEqual([]);
  });

  it("behandelt denselben pfad mit unterschiedlichem typ als zwei befunde", () => {
    const samepath = { path: "/lib/x", type: "shadercache" as const };
    expect(mergeOrphanUnreadable([{ ...compat, path: "/lib/x" }], [samepath])).toEqual([
      { path: "/lib/x", type: "compatdata" },
      samepath,
    ]);
  });

  it("behält die reihenfolge des ersten vorkommens", () => {
    expect(mergeOrphanUnreadable([shader], [compat, shader])).toEqual([shader, compat]);
  });
});
