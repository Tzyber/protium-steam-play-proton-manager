import { createPinia, setActivePinia } from "pinia";
import { afterEach, describe, expect, it } from "vitest";
import { projectSupportFacts, type SupportInput } from "../../src/core/support.js";
import type { ScanResult } from "../../src/core/types.js";
import { setLocale } from "../../src/ui/i18n/index.js";
import { useCleanupStore } from "../../src/ui/stores/cleanupStore.js";
import { formatSupportFacts } from "../../src/ui/supportText.js";
import { customTool, portal2, scanResult } from "../support/factories";

function result(overrides: Partial<ScanResult> = {}): ScanResult {
  return scanResult({
    steamRoot: "/steam",
    libraries: ["/steam/library"],
    manifestCounts: { read: 1, failed: 0 },
    compatToolCounts: { read: 1, failed: 0 },
    ...overrides,
  });
}

afterEach(() => setLocale("en"));

describe("formatSupportFacts", () => {
  it.each([
    ["de", "proton_experimental", "Proton Experimental"],
    ["en", "proton_experimental", "Proton Experimental"],
    ["de", "GE-Proton10-12", "GE-Proton10-12"],
    ["en", "GE-Proton10-12", "GE-Proton10-12"],
  ] as const)("exportiert in %s nur den freigegebenen Toolnamen %s", (locale, name, label) => {
    setLocale(locale);
    const marker = "fixture-secret-934";
    const accountId = "76561198012345678";
    const privatePath = `/home/fixture-private-user/.steam/userdata/${accountId}`;
    const currentGame = portal2({
      name: `Game ${marker}`,
      library: privatePath,
      compatTool: name,
      protonDb: { tier: "gold", confidence: marker },
      launchOptions: `TOKEN=${marker} STEAM_COMPAT_DATA_PATH=${privatePath} %command%`,
      localHeader: `https://${marker}/header.png`,
      headerImage: `https://${marker}/fallback.png`,
    });
    const facts = projectSupportFacts({
      game: currentGame,
      result: result({
        steamRoot: privatePath,
        steamUserId: accountId,
        libraries: [privatePath],
        games: [currentGame],
        compatToolsInstalled: [
          { ...customTool(marker, { internalName: name }), displayName: marker },
        ],
        warnings: [
          {
            type: "manifest",
            library: privatePath,
            manifestName: marker,
            reason: "invalid-content",
            detail: marker,
          },
        ],
      }),
    });
    const text = formatSupportFacts(facts, "0.8.0");

    expect(text).toContain(`Protium: 0.8.0\nAppID: 620\nLibrary: <steam-library-1>`);
    expect(text).toContain(`${locale === "de" ? "Zugeordnetes Tool" : "Assigned tool"}: ${label}`);
    for (const privateValue of [marker, privatePath, "fixture-private-user", accountId, "TOKEN="]) {
      expect(text).not.toContain(privateValue);
    }
    expect(
      text.endsWith(
        locale === "de"
          ? "Spielnamen und Pfade werden nicht exportiert. Steam-Libraries und Toolnamen außerhalb der Freigaberegeln erscheinen als Alias."
          : "Game names and paths are omitted. Steam libraries and tool names outside the allowlist rules are shown as aliases.",
      ),
    ).toBe(true);
  });

  it.each([
    [
      "de",
      "Scan-Abdeckung: unvollständig",
      "Scan-Abdeckung: eingeschränkt",
      "Abdeckung: Libraries 1/2 · Manifeste fehlgeschlagen 0 · Tools fehlgeschlagen 0 [lokaler Scan]",
    ],
    [
      "en",
      "Scan coverage: incomplete",
      "Scan coverage: limited",
      "Coverage: libraries 1/2 · manifests failed 0 · tools failed 0 [local scan]",
    ],
  ] as const)(
    "exportiert einen unvollständigen Scan als unvollständig in %s",
    (locale, incomplete, limited, counts) => {
      setLocale(locale);
      const currentGame = portal2();
      const facts = projectSupportFacts({
        game: currentGame,
        result: result({
          games: [currentGame],
          skippedLibraries: [{ path: "/steam/second", reason: "path-missing" }],
        }),
        cleanup: {},
      });

      expect(facts.scanCoverage).toBe("incomplete");
      const text = formatSupportFacts(facts, "0.7.1");
      expect(text).toContain(incomplete);
      expect(text).toContain(counts);
      expect(text).not.toContain(limited);
    },
  );

  const limitedOutput = [
    [
      "de",
      "Scan-Abdeckung: eingeschränkt",
      "Abdeckung: Libraries 1/1 · Manifeste fehlgeschlagen 0 · Tools fehlgeschlagen 0 [lokaler Scan]",
    ],
    [
      "en",
      "Scan coverage: limited",
      "Coverage: libraries 1/1 · manifests failed 0 · tools failed 0 [local scan]",
    ],
  ] as const;
  it.each(limitedOutput)(
    "exportiert eine fehlende Config als eingeschränkt in %s",
    (locale, limited, counts) => {
      setLocale(locale);
      const currentGame = portal2();
      const facts = projectSupportFacts({
        game: currentGame,
        result: result({ games: [currentGame], compatConfigStatus: "missing" }),
        cleanup: {},
      });

      expect(facts.scanCoverage).toBe("limited");
      const text = formatSupportFacts(facts, "0.7.1");
      expect(text).toContain(limited);
      expect(text).toContain(counts);
    },
  );
  it.each([
    [
      "de",
      "Scan-Abdeckung: vollständig [lokaler Scan]",
      "Bereinigung blockiert: Wine-Prefixe [vorhandener Anzeigestand]",
      "Bereinigung: gesperrt",
    ],
    [
      "en",
      "Scan coverage: complete [local scan]",
      "Cleanup blocked: Wine-Prefixes [existing displayed state]",
      "Cleanup: blocked",
    ],
  ] as const)(
    "nennt die cleanup-sperre des stores genau einmal und lässt das library-verdict vollständig in %s",
    (locale, complete, blockedLine, separateStateLine) => {
      setLocale(locale);
      setActivePinia(createPinia());
      const cleanup = useCleanupStore();
      cleanup.shortcutUnreadable = true;
      const currentGame = portal2();
      const facts = projectSupportFacts({
        game: currentGame,
        result: result({ games: [currentGame] }),
        cleanup: {
          scanning: cleanup.scanning,
          trashScanning: cleanup.trashScanning,
          prefixUnavailable: cleanup.prefixUnavailable,
          shaderUnavailable: cleanup.shaderUnavailable,
          trashUnavailable: cleanup.trashUnavailable,
          coverageState: cleanup.coverageState,
          incompleteDeletionsCount: cleanup.incompleteDeletions.length,
          incompleteDeletionsUnreadable: cleanup.incompleteDeletionsUnreadable.length > 0,
        },
      });

      expect(cleanup.coverageState).toBe("blocked");
      expect(facts.scanCoverage).toBe("complete");
      const lines = formatSupportFacts(facts, "0.7.1").split("\n");
      expect(lines).toContain(complete);
      expect(lines).toContain(blockedLine);
      expect(
        lines.filter((line) => line.startsWith(blockedLine.slice(0, blockedLine.indexOf(":")))),
      ).toHaveLength(1);
      expect(lines).not.toContain(separateStateLine);
    },
  );
});

describe.each(["de", "en"] as const)("kompakter Support-Beleg in %s", (locale) => {
  function render(input: Partial<SupportInput> = {}): string {
    setLocale(locale);
    const currentGame = input.game ?? portal2();
    return formatSupportFacts(
      projectSupportFacts({
        game: currentGame,
        result: result({ games: [currentGame] }),
        ...input,
      }),
      "0.9.0",
    );
  }

  it("bewahrt die vollständige Normalform als Snapshot", () => {
    const currentGame = portal2({
      appId: 668580,
      compatTool: "GE-Proton10-12",
      protonDb: { tier: "platinum", confidence: "strong" },
    });
    const text = render({
      game: currentGame,
      result: result({
        games: [currentGame],
        libraries: ["/steam/other-library", currentGame.library],
        compatToolsInstalled: [customTool("GE-Proton10-12")],
      }),
      footprint: { summary: { status: "complete", sizeBytes: 50_358_491_546 } },
      cleanup: { incompleteDeletionsCount: 0, coverageState: "complete" },
    });
    expect(text).toMatchSnapshot();
    expect(text.split("\n\n")).toHaveLength(3);
  });

  it("bewahrt die degradierte Form als Snapshot ohne erfundene Scan-Unbekanntheit", () => {
    const text = render({
      game: portal2({ compatToolSource: "unavailable", protonDb: null }),
      result: result({ compatConfigStatus: "missing", launchConfigStatus: "ambiguous" }),
      cleanup: {},
    });
    expect(text).toMatchSnapshot();
    expect(text).toContain(
      locale === "de" ? "Scan-Abdeckung: eingeschränkt" : "Scan coverage: limited",
    );
    expect(text.split("\n\n")).toHaveLength(3);
  });

  it("nennt Existenz von Prefix und Shadercache im Support-Beleg", () => {
    const text = render({
      footprint: {
        summary: { status: "complete", sizeBytes: 1024 },
        compatdata: { status: "measured", sizeBytes: 512 },
        shadercache: { status: "missing" },
        compatdataNotChecked: false,
      },
    });
    expect(text).toContain(locale === "de" ? "Wine-Prefix: vorhanden" : "Wine prefix: present");
    expect(text).toContain(
      locale === "de" ? "Shadercache: nicht vorhanden" : "Shader cache: missing",
    );
  });

  it.each([
    ["missing", "nicht gefunden", "not found"],
    ["unreadable", "unlesbar", "unreadable"],
    [undefined, "unbekannt", "unknown"],
  ] as const)("erhält Config-Störung %s an der richtigen Stelle", (status, de, en) => {
    const lines = render({ result: result({ compatConfigStatus: status }) }).split("\n");
    expect(lines[5]).toBe(
      locale === "de"
        ? `Kompatibilitäts-Config: ${de} [Config]`
        : `Compatibility config: ${en} [config]`,
    );
    expect(lines).not.toContain(
      locale === "de" ? "Tool verfügbar: ja [lokaler Scan]" : "Tool available: yes [local scan]",
    );
  });

  it.each([
    ["missing", "nicht gefunden", "not found"],
    ["unreadable", "unlesbar", "unreadable"],
    ["ambiguous", "mehrdeutig", "ambiguous"],
    [undefined, "unbekannt", "unknown"],
  ] as const)(
    "erhält Startoptionen-Störung %s auch zusammen mit Config-Störung",
    (status, de, en) => {
      for (const configMissing of [false, true]) {
        const lines = render({
          result: result({
            compatConfigStatus: configMissing ? "missing" : "available",
            launchConfigStatus: status,
          }),
        }).split("\n");
        expect(lines[configMissing ? 6 : 5]).toBe(
          locale === "de"
            ? `Startoptionen-Quelle: ${de} [Config]`
            : `Launch-options source: ${en} [config]`,
        );
      }
    },
  );

  it.each([
    ["explicit", "explizite Zuordnung", "explicit mapping"],
    ["default", "globaler Standard", "global default"],
    ["unavailable", "Zuordnung: nicht verfügbar", "Mapping: not available"],
  ] as const)("bindet die tatsächliche Quelle %s an die Toolzeile", (source, de, en) => {
    const text = render({
      game: portal2({ compatToolSource: source }),
      result: result({ defaultCompatTool: "GE-Proton10-12" }),
    });
    const tool = {
      explicit: "Proton Experimental",
      default: "GE-Proton10-12",
      unavailable: locale === "de" ? "unbekannt" : "unknown",
    }[source];
    expect(text).toContain(
      locale === "de" ? `Zugeordnetes Tool: ${tool} [${de}]` : `Assigned tool: ${tool} [${en}]`,
    );
    expect(text).not.toContain(locale === "de" ? "Quelle der Zuordnung:" : "Assignment source:");
  });

  it.each([
    ["available", "ja", "yes"],
    ["not-recognized", "nicht erkannt", "not recognized"],
    ["unknown", "unbekannt", "unknown"],
  ] as const)("trennt Tool-Verfügbarkeit %s", (availability, de, en) => {
    const currentGame = portal2();
    const text = render({
      game: currentGame,
      result: result({
        games: [currentGame],
        builtinProtonsInstalled:
          availability === "available"
            ? [{ internalName: "proton_experimental", displayName: "private-display" }]
            : [],
        warnings:
          availability === "unknown"
            ? [{ type: "compat-tool", directory: "/steam/tools", reason: "directory-unreadable" }]
            : [],
      }),
    });
    expect(text).toContain(
      locale === "de"
        ? `Tool verfügbar: ${de} [lokaler Scan]`
        : `Tool available: ${en} [local scan]`,
    );
    expect(text.split("\n")).not.toContain(
      locale === "de" ? "Tool verfügbar: nein [lokaler Scan]" : "Tool available: no [local scan]",
    );
    expect(text).not.toContain(
      locale === "de" ? "Kompatibilitäts-Config:" : "Compatibility config:",
    );
    expect(text).not.toContain(
      locale === "de" ? "Startoptionen-Quelle:" : "Launch-options source:",
    );
    if (locale === "de") expect(text.match(/verfügbar/g)).toHaveLength(1);
  });

  it.each([
    ["platinum", "Platinum"],
    ["gold", "Gold"],
    ["silver", "Silver"],
    ["bronze", "Bronze"],
    ["borked", "Borked"],
    ["unknown", null],
  ] as const)("formatiert Tier %s", (tier, label) => {
    const text = render({
      game: portal2({ protonDb: { tier, confidence: "private-confidence" } }),
    });
    if (label === null) {
      // ohne befund bleibt die quellenklammer weg: sie würde eine aussage
      // behaupten, die diese quelle nicht geliefert hat.
      expect(text).toContain(
        locale === "de" ? "ProtonDB-Tier: unbekannt" : "ProtonDB tier: unknown",
      );
      expect(text).not.toContain(locale === "de" ? "[Community-Befund]" : "[community finding]");
      return;
    }
    expect(text).toContain(
      locale === "de"
        ? `ProtonDB-Tier: ${label} [Community-Befund]`
        : `ProtonDB tier: ${label} [community finding]`,
    );
  });

  it.each(["complete", "partial"] as const)(
    "bewahrt Messstatus %s mit Null und positiver Größe",
    (status) => {
      for (const sizeBytes of [0, 4096]) {
        const text = render({ footprint: { summary: { status, sizeBytes } } });
        const size = sizeBytes === 0 ? "0 B" : "4.0 KB";
        const partial =
          status === "partial" ? (locale === "de" ? " (teilweise)" : " (partial)") : "";
        expect(text).toContain(
          locale === "de"
            ? `Bekannt belegt: ${size}${partial} [lokale Messung und Existenzprüfung]`
            : `Known footprint: ${size}${partial} [local measurement and existence check]`,
        );
      }
    },
  );

  it.each([undefined, -1, Number.NaN, Number.POSITIVE_INFINITY])(
    "ersetzt fehlende/ungültige Messung %s nicht durch Null",
    (sizeBytes) => {
      const text = render({
        footprint:
          sizeBytes === undefined ? undefined : { summary: { status: "complete", sizeBytes } },
      });
      expect(text).toContain(
        locale === "de" ? "Bekannt belegt: nicht gemessen" : "Known footprint: not measured",
      );
      expect(text).not.toContain("0 B");
    },
  );

  it.each(["prefixUnavailable", "shaderUnavailable", "trashUnavailable"] as const)(
    "zeigt jede einzelne Blockade %s",
    (area) => {
      const labels = {
        prefixUnavailable: locale === "de" ? "Wine-Prefixe" : "Wine-Prefixes",
        shaderUnavailable: locale === "de" ? "Shadercache" : "shader cache",
        trashUnavailable: locale === "de" ? "Papierkorb" : "trash",
      };
      const lines = render({ cleanup: { [area]: true } }).split("\n");
      const prefix = locale === "de" ? "Bereinigung blockiert:" : "Cleanup blocked:";
      expect(lines.filter((line) => line.startsWith(prefix))).toEqual([
        `${prefix} ${labels[area]} [${locale === "de" ? "vorhandener Anzeigestand" : "existing displayed state"}]`,
      ]);
      expect(lines).not.toContain(
        locale === "de" ? "Bereinigungsfreigabe: unbekannt" : "Cleanup clearance: unknown",
      );
    },
  );

  it.each(["scanning", "trashScanning"] as const)(
    "bewahrt alle Cleanup-Beobachtungen bei %s",
    (scanning) => {
      const lines = render({
        cleanup: {
          [scanning]: true,
          prefixUnavailable: true,
          shaderUnavailable: true,
          trashUnavailable: true,
          incompleteDeletionsCount: 3,
          incompleteDeletionsUnreadable: true,
        },
      }).split("\n");
      const start = lines.findIndex((line) => line.startsWith("Cleanup:"));
      expect(lines.slice(start, start + 8)).toEqual(
        locale === "de"
          ? [
              "Cleanup: vorhandener Anzeigestand, Aktualität unbekannt",
              "Cleanup: Prüfung läuft",
              "Bereinigung blockiert: Wine-Prefixe [vorhandener Anzeigestand]",
              "Bereinigung blockiert: Shadercache [vorhandener Anzeigestand]",
              "Bereinigung blockiert: Papierkorb [vorhandener Anzeigestand]",
              "Abgebrochene Löschung: 3 [vorhandener Anzeigestand]",
              "Claim-Prüfung: unvollständig",
              "",
            ]
          : [
              "Cleanup: existing displayed state, freshness unknown",
              "Cleanup: check in progress",
              "Cleanup blocked: Wine-Prefixes [existing displayed state]",
              "Cleanup blocked: shader cache [existing displayed state]",
              "Cleanup blocked: trash [existing displayed state]",
              "Incomplete deletion: 3 [existing displayed state]",
              "Claim check: incomplete",
              "",
            ],
      );
    },
  );

  it.each([undefined, 0, -1, Number.NaN])(
    "behauptet bei Claim-Anzahl %s keine Abwesenheit oder Freigabe",
    (count) => {
      const text = render({
        cleanup: { incompleteDeletionsCount: count, incompleteDeletionsUnreadable: true },
      });
      expect(text).toContain(
        locale === "de" ? "Abgebrochene Löschung: unbekannt" : "Incomplete deletion: unknown",
      );
      expect(text).toContain(
        locale === "de" ? "Claim-Prüfung: unvollständig" : "Claim check: incomplete",
      );
      expect(text).toContain(
        locale === "de" ? "Bereinigungsfreigabe: unbekannt" : "Cleanup clearance: unknown",
      );
    },
  );

  it.each([undefined, 0])(
    "fasst den Cleanup-Block bei Claim-Anzahl %s ohne Befund auf eine Zeile zusammen",
    (count) => {
      const text = render({
        cleanup:
          count === undefined
            ? { coverageState: "complete" }
            : { incompleteDeletionsCount: count, coverageState: "complete" },
      });
      expect(text).toContain(
        locale === "de"
          ? "Bereinigung: kein Befund im vorhandenen Anzeigestand (keine Blockade, keine abgebrochene Löschung; Aktualität und Freigabe unbekannt)"
          : "Cleanup: no findings in the displayed state (no blockade, no incomplete deletion; freshness and clearance unknown)",
      );
      expect(text).not.toContain(
        locale === "de" ? "Abgebrochene Löschung: unbekannt" : "Incomplete deletion: unknown",
      );
      expect(text).not.toContain(
        locale === "de" ? "Bereinigungsfreigabe: unbekannt" : "Cleanup clearance: unknown",
      );
    },
  );

  it("meldet cleanup als ungeprüft bei fehlendem oder unchecked Status", () => {
    for (const cleanup of [undefined, {}, { coverageState: "unchecked" as const }]) {
      const text = render(cleanup === undefined ? {} : { cleanup });
      expect(text).toContain(
        locale === "de"
          ? "Bereinigung: in dieser Sitzung noch nicht geprüft"
          : "Cleanup: not checked in this session",
      );
    }
  });

  it.each([
    ["available", "STEAM_COMPAT_DATA_PATH=/private/prefix %command%", "vorhanden", "detected"],
    ["available", undefined, "nicht gesetzt", "not set"],
    ["ambiguous", "STEAM_COMPAT_DATA_PATH=/private/prefix %command%", "unbekannt", "unknown"],
  ] as const)(
    "bewahrt den externen Compatdata-Hinweis bei Startoptionen-Status %s",
    (launchConfigStatus, launchOptions, de, en) => {
      const text = render({
        game: portal2(launchOptions === undefined ? {} : { launchOptions }),
        result: result({ launchConfigStatus }),
      });
      expect(text).toContain(
        locale === "de"
          ? `Externer Compatdata-Hinweis: ${de} [Startoptionen]`
          : `External compatdata hint: ${en} [launch options]`,
      );
      expect(text).not.toContain("/private/prefix");
      expect(text).not.toContain("STEAM_COMPAT_DATA_PATH");
    },
  );
});
