import { mkdir, symlink, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import {
  classifyOrphans,
  DELETE_CLAIM_PREFIX,
  findIncompleteDeletions,
  findOrphans,
  findSteamOwnedPrefixes,
} from "../../src/core/cleanup.js";
import { scanGames } from "../../src/core/scan/games.js";
import { orphan as makeOrphan } from "../support/factories.js";
import { buildFakeSteam, nodeFs } from "../support/fakeSteam";

async function setup() {
  const { root, lib2 } = await buildFakeSteam();
  const fs = nodeFs();
  const libraries = [root, lib2];
  const installedAppIds = new Set([570, 620, 730, 3641016077]);
  return { root, lib2, fs, libraries, installedAppIds };
}

describe("findOrphans", () => {
  it("happy path: mix installed/verwaiste, nach Typ getrennt", async () => {
    const { fs, libraries, installedAppIds } = await setup();
    const { orphans } = await findOrphans(libraries, installedAppIds, new Set(), fs);

    const compatdataOrphans = orphans.filter((o) => o.type === "compatdata");
    const shadercacheOrphans = orphans.filter((o) => o.type === "shadercache");

    expect(compatdataOrphans).toHaveLength(1);
    expect(compatdataOrphans[0]?.appId).toBe(999999);
    expect(compatdataOrphans[0]?.path).toContain("/compatdata/999999");

    expect(shadercacheOrphans).toHaveLength(1);
    expect(shadercacheOrphans[0]?.appId).toBe(888888);
    expect(shadercacheOrphans[0]?.path).toContain("/shadercache/888888");
    expect(shadercacheOrphans[0]?.type).toBe("shadercache");
  });

  it("nicht-numerisch, 0, datei statt ordner werden ignoriert", async () => {
    const { fs, libraries, installedAppIds } = await setup();
    const { orphans } = await findOrphans(libraries, installedAppIds, new Set(), fs);

    const appIds = orphans.map((o) => o.appId);
    expect(appIds).not.toContain(0);

    // "foo", "symlink_123" und "not_a_dir" → keine numerischen integer
    const paths = orphans.map((o) => o.path);
    expect(paths.every((p) => !p.includes("foo"))).toBe(true);
    expect(paths.every((p) => !p.includes("not_a_dir"))).toBe(true);
  });

  it("ignoriert nicht-kanonische Ordner mit führender Null wie 0620 (C9)", async () => {
    const { lib2, fs } = await setup();
    await mkdir(`${lib2}/steamapps/compatdata/0620`, { recursive: true });
    await mkdir(`${lib2}/steamapps/shadercache/0620`, { recursive: true });

    const { orphans } = await findOrphans([lib2], new Set(), new Set(), fs);
    expect(orphans.some((o) => o.path.endsWith("/0620"))).toBe(false);
  });

  it("parseInt-overflow (254 ziffern, NAME_MAX) → kein orphan", async () => {
    const { lib2, fs, installedAppIds } = await setup();
    const huge = "9".repeat(254); // max möglicher verzeichnisname
    await mkdir(`${lib2}/compatdata`, { recursive: true });
    await mkdir(`${lib2}/compatdata/${huge}`, { recursive: true });

    const { orphans } = await findOrphans([lib2], installedAppIds, new Set(), fs);

    expect(orphans).toEqual([]);
  });

  it("blocklistete appIDs (proton-builtin etc.) werden nicht als orphan angeboten", async () => {
    const { fs, libraries, installedAppIds } = await setup();
    // 999999 hat ein manifest (blocklist-fall wie proton-builtin 4628710):
    // prefix existiert, aber die app ist kein spiel → kein orphan.
    const { orphans } = await findOrphans(libraries, installedAppIds, new Set([999999]), fs);

    expect(orphans.map((o) => o.appId)).not.toContain(999999);
    expect(orphans.some((o) => o.appId === 888888)).toBe(true);
  });

  it("manifestloser blocklist-fall: scan → cleanup bietet den prefix als orphan an (bewusster vertrag)", async () => {
    // 4628710 (proton-builtin) hat KEIN manifest. der scan kennt die id nur
    // über manifeste als blockiert, also nicht hier; der prefix ist damit ein
    // echter rest und wird als orphan angeboten. der filter verlässt sich nie
    // auf die statische blocklist allein.
    const { root, fs } = await setup();
    await mkdir(`${root}/steamapps/compatdata/4628710`, { recursive: true });

    const scan = await scanGames(
      nodeFs(),
      root,
      [root],
      () => ({ compatTool: "default", compatToolSource: "default" }),
      null,
    );
    expect(scan.blockedAppIds.has(4628710)).toBe(false);

    const installed = new Set(scan.games.map((game) => game.appId));
    const { orphans } = await findOrphans([root], installed, scan.blockedAppIds, fs);
    expect(orphans.map((o) => o.appId)).toContain(4628710);
    // die echtes-orphan-fixture bleibt unbeeinflusst
    expect(orphans.map((o) => o.appId)).toContain(999999);
  });

  it("blocklist-fall mit manifest: scan → cleanup bietet den prefix nicht als orphan an", async () => {
    const { root, fs } = await setup();
    await mkdir(`${root}/steamapps/compatdata/4628710`, { recursive: true });
    await writeFile(
      join(root, "steamapps/appmanifest_4628710.acf"),
      `"AppState"\n{\n\t"appid"\t\t"4628710"\n\t"name"\t\t"Proton 11.0"\n}\n`,
    );

    const scan = await scanGames(
      nodeFs(),
      root,
      [root],
      () => ({ compatTool: "default", compatToolSource: "default" }),
      null,
    );
    expect(scan.blockedAppIds.has(4628710)).toBe(true);

    const installed = new Set(scan.games.map((game) => game.appId));
    const { orphans } = await findOrphans([root], installed, scan.blockedAppIds, fs);
    expect(orphans.map((o) => o.appId)).not.toContain(4628710);
  });

  it("basis-ordner fehlt → kein throw, leeres teilergebnis", async () => {
    const { fs, libraries, installedAppIds } = await setup();
    // lib2 hat keine compatdata/shadercache dirs, sollte nicht crashen; ein
    // fehlender ordner (node ENOENT) ist belegte abwesenheit und damit leer.
    const { orphans, unreadable } = await findOrphans(
      [libraries[1] as string],
      installedAppIds,
      new Set(),
      fs,
    );
    expect(orphans).toEqual([]);
    expect(unreadable).toEqual([]);
  });

  it("defekte/nicht lesbare library → skip, kein throw", async () => {
    const { fs, installedAppIds } = await setup();
    const { orphans, unreadable } = await findOrphans(
      ["/nicht/existenter/pfad"],
      installedAppIds,
      new Set(),
      fs,
    );
    expect(orphans).toEqual([]);
    // ENOENT belegt die abwesenheit; der pfad ist nicht „unlesbar“.
    expect(unreadable).toEqual([]);
  });

  it("vorhandenes aber unlesbares verzeichnis landet typ-genau in unreadable", async () => {
    const { root, fs, libraries, installedAppIds } = await setup();
    const unreadableDir = `${root}/steamapps/compatdata`;
    const originalReadDir = fs.readDir;
    fs.readDir = async (path) => {
      if (path === unreadableDir) throw new Error("EACCES: permission denied");
      return originalReadDir(path);
    };
    // exists bestätigt: der ordner ist da, nur nicht lesbar → INV-2, nicht leer.
    const originalExists = fs.exists;
    fs.exists = async (path) => (path === unreadableDir ? true : originalExists(path));

    const { orphans, unreadable } = await findOrphans(libraries, installedAppIds, new Set(), fs);

    // der typ gehört zum befund: nur compatdata ist gesperrt, nicht der shadercache
    expect(unreadable).toEqual([{ path: unreadableDir, type: "compatdata" }]);
    // die lesbaren verzeichnisse derselben und der anderen library bleiben
    expect(orphans.map((o) => o.appId)).toEqual([888888]);
  });

  it("gemischte libraries behalten lesbare orphans neben einem unlesbaren verzeichnis", async () => {
    const { root, lib2, fs, libraries, installedAppIds } = await setup();
    const unreadableDir = `${lib2}/steamapps/compatdata`;
    const originalReadDir = fs.readDir;
    const originalExists = fs.exists;
    fs.readDir = async (path) => {
      if (path === unreadableDir) throw new Error("EIO: input/output error");
      return originalReadDir(path);
    };
    fs.exists = async (path) => (path === unreadableDir ? true : originalExists(path));

    const { orphans, unreadable } = await findOrphans(libraries, installedAppIds, new Set(), fs);

    expect(unreadable).toEqual([{ path: unreadableDir, type: "compatdata" }]);
    // die lesbaren verzeichnisse der ersten library bleiben vollständig
    expect(orphans.map((o) => o.path)).toEqual([
      `${root}/steamapps/compatdata/999999`,
      `${root}/steamapps/shadercache/888888`,
    ]);
  });

  it("readDir wirft und exists wirft → pfad gilt als unlesbar (Befund 3)", async () => {
    // belegte abwesenheit braucht ENOENT/ENOTDIR oder ein exists, das den pfad
    // explizit als fehlend meldet. ein werfendes exists belegt nichts und darf
    // den lesefehler nicht in „nichts gefunden“ verwandeln (INV-2).
    const { lib2, fs, installedAppIds } = await setup();
    const unreadableDir = `${lib2}/steamapps/shadercache`;
    const originalReadDir = fs.readDir;
    const originalExists = fs.exists;
    fs.readDir = async (path) => {
      if (path === unreadableDir) throw new Error("EACCES: permission denied");
      return originalReadDir(path);
    };
    fs.exists = async (path) => {
      if (path === unreadableDir) throw new Error("EACCES: permission denied");
      return originalExists(path);
    };

    const { unreadable } = await findOrphans([lib2], installedAppIds, new Set(), fs);

    expect(unreadable).toEqual([{ path: unreadableDir, type: "shadercache" }]);
  });

  it("string-codierter symlink-rejected-fehler auf compatdata → unlesbar (Befund 8)", async () => {
    // das rust-backend rejectet mit einem rohen string ohne codepräfix. der
    // fehler belegt keine abwesenheit, und exists bestätigt den ordner:
    // der ort ist unlesbar, nicht leer.
    const { root, fs, libraries, installedAppIds } = await setup();
    const unreadableDir = `${root}/steamapps/compatdata`;
    const originalReadDir = fs.readDir;
    const originalExists = fs.exists;
    fs.readDir = async (path) => {
      if (path === unreadableDir) throw "symlink-rejected";
      return originalReadDir(path);
    };
    fs.exists = async (path) => (path === unreadableDir ? true : originalExists(path));

    const { unreadable } = await findOrphans(libraries, installedAppIds, new Set(), fs);

    expect(unreadable).toEqual([{ path: unreadableDir, type: "compatdata" }]);
  });

  it("gleiche appId in beiden typen → zwei getrennte entries", async () => {
    const { fs, libraries, installedAppIds } = await setup();
    const { orphans } = await findOrphans(libraries, installedAppIds, new Set(), fs);

    // 888888 existiert nur als shadercache, 999999 nur als compatdata
    const byAppId = new Map<number, { compatdata: boolean; shadercache: boolean }>();
    for (const o of orphans) {
      const entry = byAppId.get(o.appId) ?? { compatdata: false, shadercache: false };
      if (o.type === "compatdata") entry.compatdata = true;
      if (o.type === "shadercache") entry.shadercache = true;
      byAppId.set(o.appId, entry);
    }

    // 999999 vom typ compatdata
    expect(byAppId.get(999999)?.compatdata).toBe(true);
    expect(byAppId.get(999999)?.shadercache).toBe(false);
  });

  it("symlink als eintrag → nicht als orphan gemeldet", async () => {
    const { fs, libraries, installedAppIds } = await setup();
    const { orphans } = await findOrphans(libraries, installedAppIds, new Set(), fs);

    const paths = orphans.map((o) => o.path);
    expect(paths.every((p) => !p.includes("symlink"))).toBe(true);
  });

  it("shortcut-appId in installedAppIds → prefix nicht als orphan", async () => {
    const { fs, libraries } = await setup();
    const installedWithShortcut = new Set([570, 620, 730, 3641016077]);
    const { orphans } = await findOrphans(libraries, installedWithShortcut, new Set(), fs);

    const shortcutPrefix = orphans.find((o) => o.appId === 3641016077);
    expect(shortcutPrefix).toBeUndefined();
  });

  it("shortcut-bereich-appId (2^31..2^32-1) wird nach shortcut-entfernung als orphan angeboten", async () => {
    const { fs, libraries } = await setup();
    // 3641016077 ist NICHT mehr als shortcut installiert: sein prefix ist ein
    // echter rest und muss angeboten werden (früher still unsichtbar wegen der
    // 2^31-1-grenze in parseSafeAppId; das rust-backend akzeptiert u32::MAX).
    const withoutShortcut = new Set([570, 620, 730]);
    const { orphans } = await findOrphans(libraries, withoutShortcut, new Set(), fs);

    const shortcutPrefix = orphans.find((o) => o.appId === 3641016077);
    expect(shortcutPrefix).toBeDefined();
    expect(shortcutPrefix?.type).toBe("compatdata");
  });
});

describe("findSteamOwnedPrefixes", () => {
  it("findet compatdata-Prefixes blocklisteter AppIDs mit Pfad und appId", async () => {
    const { root, fs, libraries } = await setup();
    const blocked = new Set([4628710]);
    await mkdir(`${root}/steamapps/compatdata/4628710`, { recursive: true });

    const { prefixes, unreadable } = await findSteamOwnedPrefixes(libraries, blocked, fs);

    expect(prefixes).toEqual([
      {
        appId: 4628710,
        path: `${root}/steamapps/compatdata/4628710`,
        library: root,
      },
    ]);
    expect(unreadable).toEqual([]);
  });

  it("durchsucht kein shadercache", async () => {
    const { root, fs, libraries } = await setup();
    const blocked = new Set([4628710]);
    await mkdir(`${root}/steamapps/shadercache/4628710`, { recursive: true });

    const { prefixes } = await findSteamOwnedPrefixes(libraries, blocked, fs);

    expect(prefixes).toEqual([]);
  });

  it("zählt claim-reste nicht mit", async () => {
    const { root, fs, libraries } = await setup();
    const blocked = new Set([4628710]);
    await mkdir(`${root}/steamapps/compatdata/${DELETE_CLAIM_PREFIX}4628710`, {
      recursive: true,
    });

    const { prefixes } = await findSteamOwnedPrefixes(libraries, blocked, fs);

    expect(prefixes).toEqual([]);
  });

  it("liefert eine leere liste statt undefined, wenn nichts gefunden wird", async () => {
    const { fs, libraries } = await setup();

    const { prefixes } = await findSteamOwnedPrefixes(libraries, new Set(), fs);

    expect(prefixes).toEqual([]);
  });

  it("konsistenz: filter und meldung beschreiben dieselbe menge", async () => {
    const { root, fs, libraries, installedAppIds } = await setup();
    const blocked = new Set([4628710]);
    await mkdir(`${root}/steamapps/compatdata/4628710`, { recursive: true }); // steam-eigen (gefiltert)
    await mkdir(`${root}/steamapps/compatdata/999999`, { recursive: true }); // echtes orphan

    const { orphans } = await findOrphans(libraries, installedAppIds, blocked, fs);
    const { prefixes: owned } = await findSteamOwnedPrefixes(libraries, blocked, fs);

    const orphanPaths = new Set(orphans.map((o) => o.path));
    const ownedPaths = new Set(owned.map((p) => p.path));
    for (const path of orphanPaths) {
      expect(ownedPaths.has(path)).toBe(false);
    }
    for (const path of ownedPaths) {
      expect(orphanPaths.has(path)).toBe(false);
    }
    // beide bekannten verzeichnisse müssen in genau einer liste stecken
    expect(orphanPaths.has(`${root}/steamapps/compatdata/999999`)).toBe(true);
    expect(ownedPaths.has(`${root}/steamapps/compatdata/4628710`)).toBe(true);
  });
});

describe("gemeinsamer compat-Iterator (K-05)", () => {
  it("findOrphans und findSteamOwnedPrefixes wenden dieselben Ausschlüsse an", async () => {
    // der gemeinsame iterator garantiert, dass claim-rest, symlink,
    // nicht-numerischer name und datei auf beiden seiten gleich behandelt
    // werden; ein auseinanderdriften der filter fällt hier auf.
    const { root, fs, libraries, installedAppIds } = await setup();
    const blocked = new Set([4628710]);
    await mkdir(`${root}/steamapps/compatdata/${DELETE_CLAIM_PREFIX}1337`, { recursive: true });
    await symlink("/etc", `${root}/steamapps/compatdata/symlink_1338`, "dir");
    await mkdir(`${root}/steamapps/compatdata/nicht-numerisch`, { recursive: true });
    await writeFile(`${root}/steamapps/compatdata/1339`, "datei statt ordner");
    await mkdir(`${root}/steamapps/compatdata/4628710`, { recursive: true }); // blocklistet
    await mkdir(`${root}/steamapps/compatdata/999999`, { recursive: true }); // echtes orphan

    const { orphans } = await findOrphans(libraries, installedAppIds, blocked, fs);
    const { prefixes: owned } = await findSteamOwnedPrefixes(libraries, blocked, fs);

    const compatdataPaths = [...orphans, ...owned]
      .map((entry) => entry.path)
      .filter((path) => path.includes("compatdata"));
    expect(compatdataPaths).toEqual([
      `${root}/steamapps/compatdata/999999`,
      `${root}/steamapps/compatdata/4628710`,
    ]);
    expect(
      orphans.filter((entry) => entry.type === "compatdata").map((entry) => entry.appId),
    ).toEqual([999999]);
    expect(owned.map((entry) => entry.appId)).toEqual([4628710]);
  });

  it("beide Scans melden dasselbe unlesbare compatdata typ-genau", async () => {
    // entkoppelt (Befund 1): findSteamOwnedPrefixes verwirft sein Set nicht
    // mehr, sondern meldet den ort selbst. Beide Scans sehen dieselben
    // libraries und typen, deshalb ist die doppelung erwartbar; der store
    // dedupliziert nach `path+type` (mergeOrphanUnreadable).
    const { root, fs, libraries, installedAppIds } = await setup();
    const unreadableDir = `${root}/steamapps/compatdata`;
    const originalReadDir = fs.readDir;
    const originalExists = fs.exists;
    fs.readDir = async (path) => {
      if (path === unreadableDir) throw new Error("EACCES: permission denied");
      return originalReadDir(path);
    };
    fs.exists = async (path) => (path === unreadableDir ? true : originalExists(path));

    const { prefixes, unreadable: ownedUnreadable } = await findSteamOwnedPrefixes(
      libraries,
      new Set([4628710]),
      fs,
    );
    const { orphans, unreadable } = await findOrphans(
      libraries,
      installedAppIds,
      new Set([4628710]),
      fs,
    );

    // kein throw, keine prefixes aus dem unlesbaren ort
    expect(prefixes).toEqual([]);
    // die unlesbare herkunft wird nicht als „nichts gefunden“ ausgegeben:
    // nur der lesbare shadercache-rest steht als orphan, der ort selbst muss
    // typ-genau gemeldet werden (INV-2).
    expect(orphans.map((entry) => entry.type)).toEqual(["shadercache"]);
    expect(unreadable).toEqual([{ path: unreadableDir, type: "compatdata" }]);
    expect(ownedUnreadable).toEqual([{ path: unreadableDir, type: "compatdata" }]);
  });
});

describe("findIncompleteDeletions", () => {
  it("findet Claims je Typ und schließt Dateien, Symlinks und Orphans aus", async () => {
    const { root, lib2, fs, libraries, installedAppIds } = await setup();
    const compatClaim = `${root}/steamapps/compatdata/${DELETE_CLAIM_PREFIX}compat`;
    const shaderClaim = `${lib2}/steamapps/shadercache/${DELETE_CLAIM_PREFIX}shader`;
    const fileClaim = `${root}/steamapps/compatdata/${DELETE_CLAIM_PREFIX}file`;
    const symlinkClaim = `${root}/steamapps/compatdata/${DELETE_CLAIM_PREFIX}symlink`;

    await mkdir(compatClaim, { recursive: true });
    await mkdir(shaderClaim, { recursive: true });
    await writeFile(fileClaim, "kein verzeichnis");
    await symlink(compatClaim, symlinkClaim, "dir");

    const incomplete = await findIncompleteDeletions(libraries, root, fs);
    expect(incomplete.entries).toHaveLength(2);
    expect(incomplete.unreadable).toEqual([]);
    expect(incomplete.entries.map((entry) => entry.name)).toEqual(
      expect.arrayContaining([`${DELETE_CLAIM_PREFIX}compat`, `${DELETE_CLAIM_PREFIX}shader`]),
    );
    expect(incomplete.entries.find((entry) => entry.path === compatClaim)?.type).toBe("compatdata");
    expect(incomplete.entries.find((entry) => entry.path === shaderClaim)?.type).toBe(
      "shadercache",
    );

    const { orphans } = await findOrphans(libraries, installedAppIds, new Set(), fs);
    expect(orphans.every((entry) => !entry.path.includes(DELETE_CLAIM_PREFIX))).toBe(true);
  });

  it("findet Claim-Reste im papierkorb (abgebrochener trash-delete)", async () => {
    const { root, lib2, fs, libraries } = await setup();
    const trashClaim = `${root}/steamapps/.protium-trash/${DELETE_CLAIM_PREFIX}trash`;
    const trashClaim2 = `${lib2}/steamapps/.protium-trash/${DELETE_CLAIM_PREFIX}trash2`;
    await mkdir(trashClaim, { recursive: true });
    await mkdir(trashClaim2, { recursive: true });

    const incomplete = await findIncompleteDeletions(libraries, root, fs);

    const trashRest = incomplete.entries.find((entry) => entry.path === trashClaim);
    expect(trashRest).toBeDefined();
    expect(trashRest?.type).toBe("trash");
    expect(trashRest?.library).toBe(root);
    expect(incomplete.entries.some((entry) => entry.path === trashClaim2)).toBe(true);
    expect(incomplete.unreadable).toEqual([]);
  });

  it("findet Claim-Reste in compatibilitytools.d (abgebrochener tool-delete)", async () => {
    const { root, fs, libraries } = await setup();
    const toolClaim = `${root}/compatibilitytools.d/${DELETE_CLAIM_PREFIX}tool`;
    await mkdir(toolClaim, { recursive: true });

    const incomplete = await findIncompleteDeletions(libraries, root, fs);

    const toolRest = incomplete.entries.find((entry) => entry.path === toolClaim);
    expect(toolRest).toBeDefined();
    expect(toolRest?.type).toBe("compat-tool");
    expect(toolRest?.library).toBe(root);
    expect(incomplete.unreadable).toEqual([]);
  });

  it("überspringt fehlende oder nicht lesbare basisordner", async () => {
    const { fs } = await setup();

    await expect(
      findIncompleteDeletions(["/nicht/existenter/pfad"], "/nicht/steam", fs),
    ).resolves.toEqual({ entries: [], unreadable: [] });
  });

  it("meldet lesefehler je claim-parent und behält lesbare claims", async () => {
    const { root, fs, libraries } = await setup();
    const readableClaim = `${root}/steamapps/compatdata/${DELETE_CLAIM_PREFIX}readable`;
    await mkdir(readableClaim, { recursive: true });

    const originalReadDir = fs.readDir;
    const unreadableDir = `${root}/steamapps/shadercache`;
    fs.readDir = async (path) => {
      if (path === unreadableDir) throw new Error("EACCES: permission denied");
      return originalReadDir(path);
    };

    const incomplete = await findIncompleteDeletions(libraries, root, fs);

    expect(incomplete.entries).toEqual([
      {
        path: readableClaim,
        library: root,
        type: "compatdata",
        name: `${DELETE_CLAIM_PREFIX}readable`,
      },
    ]);
    expect(incomplete.unreadable).toContain(unreadableDir);
  });

  it("meldet einen fehlerhaften claim-parent auch ohne claim als unvollständig", async () => {
    const { root, fs, libraries } = await setup();
    const unreadableDir = `${root}/compatibilitytools.d`;
    const originalReadDir = fs.readDir;
    fs.readDir = async (path) => {
      if (path === unreadableDir) throw new Error("EIO: input/output error");
      return originalReadDir(path);
    };

    const incomplete = await findIncompleteDeletions(libraries, root, fs);

    expect(incomplete.entries).toEqual([]);
    expect(incomplete.unreadable).toContain(unreadableDir);
  });

  it("überspringt einen claim-parent nur wenn exists ihn explizit als fehlend bestätigt", async () => {
    const { root, fs, libraries } = await setup();
    const missingDir = `${root}/steamapps/shadercache`;
    const originalReadDir = fs.readDir;
    const originalExists = fs.exists;
    fs.readDir = async (path) => {
      if (path === missingDir) throw new Error("request not found while reading directory");
      return originalReadDir(path);
    };
    fs.exists = async (path) => (path === missingDir ? false : originalExists(path));

    const incomplete = await findIncompleteDeletions(libraries, root, fs);

    expect(incomplete.unreadable).not.toContain(missingDir);
  });

  it("meldet einen claim-parent bei unspezifischem readDir- oder exists-fehler", async () => {
    const { root, fs, libraries } = await setup();
    const unreadableDir = `${root}/steamapps/shadercache`;
    const originalReadDir = fs.readDir;
    const originalExists = fs.exists;
    fs.readDir = async (path) => {
      if (path === unreadableDir) throw new Error("request not found while reading directory");
      return originalReadDir(path);
    };
    fs.exists = async (path) => {
      if (path === unreadableDir) throw new Error("EACCES: permission denied");
      return originalExists(path);
    };

    const incomplete = await findIncompleteDeletions(libraries, root, fs);

    expect(incomplete.unreadable).toContain(unreadableDir);
  });
});

describe("classifyOrphans", () => {
  const orphan = (appId: number, type: "compatdata" | "shadercache") => ({
    ...makeOrphan(appId, type),
    path: `/lib/steamapps/${type}/${appId}`,
    library: "/lib",
  });

  it("markiert shortcut-bereich-appIDs als potentialShortcut", () => {
    // die 2^31-kante selbst, nicht nur ein wert weit dahinter: `>` statt
    // `>=` in classifyOrphans muss hier rot werden.
    const [atThreshold, belowThreshold] = classifyOrphans(
      [orphan(2_147_483_648, "compatdata"), orphan(2_147_483_647, "compatdata")],
      false,
    );

    expect(atThreshold?.potentialShortcut).toBe(true);
    expect(belowThreshold?.potentialShortcut).toBeUndefined();
  });

  it("behält ohne shortcut-fehler beide typen", () => {
    const entries = classifyOrphans([orphan(1, "compatdata"), orphan(2, "shadercache")], false);

    expect(entries.map((entry) => entry.type)).toEqual(["compatdata", "shadercache"]);
  });

  it("fail-closed: unlesbare shortcuts lassen nur shadercache stehen", () => {
    const entries = classifyOrphans([orphan(1, "compatdata"), orphan(2, "shadercache")], true);

    expect(entries.map((entry) => entry.type)).toEqual(["shadercache"]);
  });
});
