// die mock-preamble muss vor jedem src-/store-import geladen werden.
// biome-ignore assist/source/organizeImports: mock-registrierung muss vor den modul-importen laufen
import {
  fakeScanResult,
  mockGeTargetArch,
  mockHttpGet,
  mockInstallGeProton,
  release,
} from "./protonStore.preamble";
import { MOCK_TOKEN_TTL_MS } from "../support/mockTokenTtl";
import { customTool, game } from "../support/factories";
import { createPinia, setActivePinia } from "pinia";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { tauriPorts } from "../../src/core/adapters/tauri";
import { formatError } from "../../src/ui/formatError";
import { setLocale, t } from "../../src/ui/i18n";
import { useConfirmStore } from "../../src/ui/stores/confirmStore";
import { useProtonStore } from "../../src/ui/stores/protonStore";
import { useScanStore } from "../../src/ui/stores/scanStore";

describe("protonStore warnung (sha512-fetch-fehler)", () => {
  const withSha = {
    ...release,
    sha512Url:
      "https://github.com/GloriousEggroll/proton-ge-custom/releases/download/GE-Proton9-27/GE-Proton9-27.sha512sum",
  };

  beforeEach(() => {
    setActivePinia(createPinia());
    setLocale("de");
    mockInstallGeProton.mockClear();
    mockHttpGet.mockReset();
    mockHttpGet.mockResolvedValue({
      status: 200,
      ok: true,
      text: `${"a".repeat(128)}  x.tar.gz`,
      headers: {},
    });
    mockInstallGeProton.mockResolvedValue("verified");
  });

  function installWithSha() {
    const scanStore = useScanStore();
    scanStore.result = fakeScanResult();
    scanStore.runScan = vi.fn(async () => {});
    const store = useProtonStore();
    store.releases = [withSha];
    return store;
  }

  it("clearWarning entfernt die warnung (wegklickbar über das ×)", () => {
    const store = installWithSha();
    store._warningTag = withSha.tag;
    store.clearWarning();
    expect(store.warning).toBeNull();
  });

  it("unverified-ergebnis → warning mit tag gesetzt", async () => {
    mockInstallGeProton.mockResolvedValueOnce("unverified");
    const store = installWithSha();

    store.queueInstall(withSha);

    await vi.waitFor(() => {
      expect(store.jobs[withSha.tag]).toBeUndefined();
    });
    expect(store.warning).toEqual({
      tag: withSha.tag,
      msg: "GE-Proton9-27 ohne Verifikation installiert (Prüfsumme nicht abrufbar)",
    });
  });

  it("übersetzt die warnung bei sprachwechsel reaktiv (de -> en)", async () => {
    mockInstallGeProton.mockResolvedValueOnce("unverified");
    const store = installWithSha();

    store.queueInstall(withSha);

    await vi.waitFor(() => {
      expect(store.jobs[withSha.tag]).toBeUndefined();
    });
    expect(store.warning?.msg).toBe(
      "GE-Proton9-27 ohne Verifikation installiert (Prüfsumme nicht abrufbar)",
    );

    setLocale("en");
    expect(store.warning?.msg).toBe(
      `${withSha.tag} installed without verification (checksum unavailable)`,
    );
  });

  it("verifizierter reinstall desselben tags räumt alte warnung + loadError", async () => {
    mockInstallGeProton.mockResolvedValueOnce("verified");
    const store = installWithSha();
    store._warningTag = withSha.tag;
    store._loadErrorSource = { kind: "error", error: "alter fehler" };

    store.queueInstall(withSha);

    await vi.waitFor(() => {
      expect(store.jobs[withSha.tag]).toBeUndefined();
    });
    expect(store.warning).toBeNull();
    expect(store.loadError).toBeNull();
  });

  it("install-fail → keine warning neben loadError", async () => {
    mockInstallGeProton.mockRejectedValueOnce(new Error("unavailable: install"));
    const store = installWithSha();

    store.queueInstall(withSha);

    await vi.waitFor(() => {
      expect(store.jobs[withSha.tag]).toBeUndefined();
    });
    expect(store.warning).toBeNull();
    expect(store.loadError).not.toBeNull();
  });
});

describe("protonStore.remove", () => {
  beforeEach(() => {
    setActivePinia(createPinia());
    setLocale("de");
    useScanStore().runScan = vi.fn(async () => {});
    vi.mocked(tauriPorts.system.prepareDelete).mockReset();
    vi.mocked(tauriPorts.system.prepareDelete).mockResolvedValue({
      token: "tok-ge",
      expiresAt: Date.now() + MOCK_TOKEN_TTL_MS,
      targetType: "compatTool",
      targetPath: "/root/compatibilitytools.d/GE-Proton9-27",
      consequences: [],
    });
    vi.mocked(tauriPorts.system.executeDelete).mockReset();
    vi.mocked(tauriPorts.system.executeDelete).mockResolvedValue({
      deletedPath: "/root/compatibilitytools.d/GE-Proton9-27",
    });
    vi.mocked(tauriPorts.system.cancelDelete).mockReset();
    vi.mocked(tauriPorts.system.cancelDelete).mockResolvedValue(undefined);
  });

  it("reserviert vor prepareDelete und blockiert parallele GE-entfernung", async () => {
    const scan = useScanStore();
    scan.result = fakeScanResult();
    const store = useProtonStore();
    const prepareSpy = vi.spyOn(tauriPorts.system, "prepareDelete");
    let resolvePrepare:
      | ((value: {
          token: string;
          expiresAt: number;
          targetType: "compatTool";
          targetPath: string;
          consequences: never[];
        }) => void)
      | undefined;
    prepareSpy.mockImplementation(
      () =>
        new Promise((resolve) => {
          resolvePrepare = resolve;
        }),
    );

    const firstRemove = store.remove(customTool("GE-Proton9-27", { sizeBytes: 1000 }));
    await vi.waitFor(() => expect(prepareSpy).toHaveBeenCalledTimes(1));

    await store.remove({
      name: "GE-Proton10-1",
      internalName: "GE-Proton10-1",
      displayName: "GE-Proton10-1",
      sizeBytes: 1000,
      source: "user",
      usedBy: [],
      steamUsable: true,
    });

    expect(prepareSpy).toHaveBeenCalledTimes(1);
    expect(store.busyRemove).toBe("GE-Proton9-27");
    expect(useConfirmStore().reserved).toBe(true);

    resolvePrepare?.({
      token: "tok-ge-first",
      expiresAt: Date.now() + MOCK_TOKEN_TTL_MS,
      targetType: "compatTool",
      targetPath: "/root/compatibilitytools.d/GE-Proton9-27",
      consequences: [],
    });
    await firstRemove;
    expect(useConfirmStore().pending).not.toBeNull();

    useConfirmStore().cancel();
    expect(useConfirmStore().reserved).toBe(false);
    expect(store.busyRemove).toBeNull();
  });

  it("gibt die reservierung nach einem prepare-fehler frei", async () => {
    const scan = useScanStore();
    scan.result = fakeScanResult();
    vi.mocked(tauriPorts.system.prepareDelete).mockRejectedValueOnce(
      new Error("unreadable: prepare"),
    );
    const store = useProtonStore();

    await store.remove(customTool("GE-Proton9-27", { sizeBytes: 1000 }));

    expect(useConfirmStore().reserved).toBe(false);
    expect(store.busyRemove).toBeNull();
    expect(store.removeError).toContain("unlesbar");
    // der löschfehler darf nicht im feld des release-ladens landen, sonst
    // rendert die ansicht ihn unter der release-überschrift.
    expect(store.loadError).toBeNull();
  });

  it("lokalisiert die steam-läuft-ablehnung beim vorbereiten", async () => {
    const scan = useScanStore();
    scan.result = fakeScanResult();
    vi.mocked(tauriPorts.system.prepareDelete).mockRejectedValueOnce(new Error("steam-running"));
    const store = useProtonStore();

    await store.remove(customTool("GE-Proton9-27", { sizeBytes: 1000 }));

    expect(store.removeError).toContain("steam läuft");
    expect(store.loadError).toBeNull();
    expect(store.busyRemove).toBeNull();
    expect(useConfirmStore().reserved).toBe(false);
  });

  it("hält release-fehler und löschfehler getrennt", async () => {
    // beide richtungen: ein bestehender release-fehler überlebt den
    // löschversuch, und der löschfehler überschreibt ihn nicht.
    const scan = useScanStore();
    scan.result = fakeScanResult();
    vi.mocked(tauriPorts.system.prepareDelete).mockRejectedValueOnce(
      new Error("unreadable: prepare"),
    );
    const store = useProtonStore();
    store._loadErrorSource = { kind: "no-releases" };

    await store.remove(customTool("GE-Proton9-27", { sizeBytes: 1000 }));

    expect(store.loadError).toBe(t("proton.noReleases"));
    expect(store.removeError).toContain("unlesbar");
  });

  it("ergänzt den prefix-satz im löschdialog", async () => {
    const scan = useScanStore();
    scan.result = fakeScanResult();
    const store = useProtonStore();

    await store.remove(customTool("GE-Proton9-27", { sizeBytes: 1000 }));

    expect(useConfirmStore().pending?.message).toContain("Prefixes der Spiele bleiben erhalten");
    useConfirmStore().cancel();
  });

  it.each(["de", "en"] as const)(
    "zeigt im GE-Entfernungsdialog explizite Zuordnungen, Prefixe mit diesem Stand und Abgrenzungshinweis (%s)",
    async (locale) => {
      setLocale(locale);
      const scan = useScanStore();
      const tool = customTool("GE-Proton9-27", { sizeBytes: 1000 });
      scan.result = {
        ...fakeScanResult(),
        games: [
          {
            appId: 101,
            name: "Game 101",
            library: "/root",
            compatTool: "default",
            compatToolSource: "default",
            protonDb: null,
            localHeader: null,
            headerImage: null,
          },
          {
            appId: 102,
            name: "Game 102",
            library: "/root",
            compatTool: "default",
            compatToolSource: "default",
            protonDb: null,
            localHeader: null,
            headerImage: null,
          },
        ],
        compatToolsInstalled: [tool],
      };
      scan.prefixMetaStatus = "ready";
      scan.prefixMetaByAppId = {
        101: { appId: 101, library: "/root", state: "ok", toolDir: "GE-Proton9-27" },
        102: { appId: 102, library: "/root", state: "ok", toolDir: "GE-Proton9-27" },
      };
      vi.mocked(tauriPorts.system.prepareDelete).mockResolvedValueOnce({
        token: "tok-ge",
        expiresAt: Date.now() + MOCK_TOKEN_TTL_MS,
        targetType: "compatTool",
        targetPath: "/root/compatibilitytools.d/GE-Proton9-27",
        consequences: [
          {
            path: "/root/compatibilitytools.d/GE-Proton9-27",
            action: "permanentDelete",
            description: "delete",
            affectedAppIds: [],
          },
        ],
      });
      const store = useProtonStore();

      await store.remove(tool);
      const msg = useConfirmStore().pending?.message ?? "";
      if (locale === "de") {
        expect(msg).toContain("Explizite Zuordnungen: 0");
        expect(msg).toContain("Prefixes mit diesem Stand: 2");
        expect(msg).toContain("kein vollständiger Nutzungsbeweis");
      } else {
        expect(msg).toContain("explicit mappings: 0");
        expect(msg).toContain("prefixes with this format state: 2");
        expect(msg).toContain("not complete proof of usage");
      }
      expect(msg).not.toMatch(/ungenutzt|verschwendet|kann gelöscht werden|safe to delete|wasted/i);
      useConfirmStore().cancel();
    },
  );

  it("zeigt im GE-Entfernungsdialog nicht gemessen statt 0 wenn Prefix-Metadaten fehlen (Q3)", async () => {
    setLocale("de");
    const scan = useScanStore();
    const tool = customTool("GE-Proton9-27", { sizeBytes: 1000 });
    scan.result = fakeScanResult();
    scan.prefixMetaStatus = "unavailable";
    const store = useProtonStore();

    await store.remove(tool);
    const msg = useConfirmStore().pending?.message ?? "";
    expect(msg).toContain("Prefixes mit diesem Stand: nicht gemessen");
    expect(msg).not.toContain("Prefixes mit diesem Stand: 0");
    useConfirmStore().cancel();
  });

  it("zählt beim Entfernen eines nutzbaren GE-Tools Prefixe ohne Shadowing durch vorgeschaltete unbrauchbare Ordner", async () => {
    setLocale("de");
    const scan = useScanStore();
    const shadow = customTool("GE-Proton9-27-v", {
      internalName: "OtherBroken",
      displayName: "OtherBroken",
      steamUsable: false,
    });
    const tool = customTool("GE-Proton9-27", {
      internalName: "GE-Proton9-27-v",
      steamUsable: true,
    });
    scan.result = {
      ...fakeScanResult(),
      games: [game({ appId: 101, library: "/root" })],
      compatToolsInstalled: [shadow, tool],
    };
    scan.prefixMetaStatus = "ready";
    scan.prefixMetaByAppId = {
      101: { appId: 101, library: "/root", state: "ok", version: "GE-Proton9-27-v" },
    };
    const store = useProtonStore();

    await store.remove(tool);
    const msg = useConfirmStore().pending?.message ?? "";
    expect(msg).toContain("Prefixes mit diesem Stand: 1");
    useConfirmStore().cancel();
  });

  it("zählt beim Entfernen eines unbrauchbaren User-GE-Ordners passende toolDir-Prefixe weiterhin mit", async () => {
    setLocale("de");
    const scan = useScanStore();
    const unusableTool = customTool("GE-Proton9-27", {
      sizeBytes: 1000,
      steamUsable: false,
    });
    scan.result = {
      ...fakeScanResult(),
      games: [game({ appId: 101, library: "/root" })],
      compatToolsInstalled: [unusableTool],
    };
    scan.prefixMetaStatus = "ready";
    scan.prefixMetaByAppId = {
      101: { appId: 101, library: "/root", state: "ok", toolDir: "GE-Proton9-27" },
    };
    const store = useProtonStore();

    await store.remove(unusableTool);
    const msg = useConfirmStore().pending?.message ?? "";
    expect(msg).toContain("Prefixes mit diesem Stand: 1");
    useConfirmStore().cancel();
  });

  it("löscht nur benutzerdefinierte GE-Proton Tools", async () => {
    const scan = useScanStore();
    scan.result = fakeScanResult();
    const store = useProtonStore();
    const prepareSpy = vi.spyOn(tauriPorts.system, "prepareDelete");
    const executeSpy = vi.spyOn(tauriPorts.system, "executeDelete");

    await store.remove(customTool("GE-Proton9-27", { sizeBytes: 1000 }));
    // der dialog wartet auf die bestätigung; erst der klick führt das löschen aus
    await useConfirmStore().confirm();
    expect(prepareSpy).toHaveBeenCalledWith({
      targetType: "compatTool",
      path: "/root/compatibilitytools.d/GE-Proton9-27",
      steamRoot: "/root",
    });
    expect(executeSpy).toHaveBeenCalledWith("tok-ge");

    prepareSpy.mockClear();
    executeSpy.mockClear();
    await store.remove({
      name: "Proton-Custom",
      internalName: "Proton-Custom",
      displayName: "Proton-Custom",
      sizeBytes: 1000,
      source: "user",
      usedBy: [],
      steamUsable: true,
    });
    expect(prepareSpy).not.toHaveBeenCalled();
    expect(executeSpy).not.toHaveBeenCalled();

    await store.remove(customTool("GE-Proton9-27", { sizeBytes: 1000, source: "system" }));
    expect(prepareSpy).not.toHaveBeenCalled();
    expect(executeSpy).not.toHaveBeenCalled();
  });

  it("onError räumt busyRemove nach execute-fehler auf", async () => {
    const scan = useScanStore();
    scan.result = fakeScanResult();
    const store = useProtonStore();
    vi.spyOn(tauriPorts.system, "executeDelete").mockRejectedValueOnce(new Error("token-expired"));

    await store.remove(customTool("GE-Proton9-27", { sizeBytes: 1000 }));
    await useConfirmStore().confirm();

    expect(store.busyRemove).toBeNull();
    expect(store.removeError).toContain("Bestätigung ist abgelaufen");
    expect(store.loadError).toBeNull();
  });

  it("gibt das vorbereitete Token über cancelDelete frei, wenn der Dialog abgebrochen wird (S-10)", async () => {
    const scan = useScanStore();
    scan.result = fakeScanResult();
    const store = useProtonStore();
    const cancelSpy = vi.spyOn(tauriPorts.system, "cancelDelete");

    await store.remove(customTool("GE-Proton9-27", { sizeBytes: 1000 }));
    expect(useConfirmStore().pending).not.toBeNull();

    useConfirmStore().cancel();

    expect(cancelSpy).toHaveBeenCalledExactlyOnceWith("tok-ge");
    expect(store.busyRemove).toBeNull();
  });

  it("erkennt extraktionsreste bei incomplete-fehler und entfernt sie über delete-pipeline", async () => {
    const scan = useScanStore();
    scan.result = fakeScanResult();
    const store = useProtonStore();
    const prepareSpy = vi.spyOn(tauriPorts.system, "prepareDelete");
    const executeSpy = vi.spyOn(tauriPorts.system, "executeDelete");
    mockInstallGeProton.mockRejectedValueOnce(
      new Error(
        "incomplete: incomplete extraction leftovers found: .protium-extract-4210-18b9f3c2d1e0a400-1072-1, .protium-extract-456-def; remove them manually",
      ),
    );
    store.releases = [release];
    store.queueInstall(release);
    await vi.waitFor(() => {
      expect(store.jobs[release.tag]).toBeUndefined();
    });

    expect(store.extractLeftovers).toEqual([
      ".protium-extract-4210-18b9f3c2d1e0a400-1072-1",
      ".protium-extract-456-def",
    ]);

    await store.removeLeftover("../evil");
    expect(prepareSpy).not.toHaveBeenCalled();

    await store.removeLeftover(".protium-extract-4210-18b9f3c2d1e0a400-1072-1");
    await useConfirmStore().confirm();
    expect(prepareSpy).toHaveBeenCalledWith({
      targetType: "extractLeftover",
      path: "/root/compatibilitytools.d/.protium-extract-4210-18b9f3c2d1e0a400-1072-1",
      steamRoot: "/root",
    });
    expect(executeSpy).toHaveBeenCalledWith("tok-ge");
    expect(store.extractLeftovers).toEqual([".protium-extract-456-def"]);
    expect(store.loadError).not.toBeNull();

    await store.removeLeftover(".protium-extract-456-def");
    await useConfirmStore().confirm();
    expect(store.extractLeftovers).toEqual([]);
    expect(store.loadError).toBeNull();
  });
});

describe("protonStore fehler-lokalisierung (de -> en)", () => {
  beforeEach(() => {
    setActivePinia(createPinia());
    setLocale("de");
    useScanStore().result = fakeScanResult();
    useScanStore().runScan = vi.fn(async () => {});
    mockGeTargetArch.mockReset();
    mockGeTargetArch.mockResolvedValue("x86_64");
    mockHttpGet.mockReset();
    mockInstallGeProton.mockReset();
    vi.mocked(tauriPorts.system.prepareDelete).mockReset();
  });

  it("aktualisiert loadError für alle 4 Varianten reaktiv bei Sprachwechsel (de -> en)", async () => {
    const store = useProtonStore();

    // 1. no-releases
    mockHttpGet.mockResolvedValueOnce({ status: 403, ok: false, text: "", headers: {} });
    await store.loadReleases();
    expect(store.loadError).toBe("keine releases (offline oder rate-limit?)");
    setLocale("en");
    expect(store.loadError).toBe("no releases (offline or rate-limit?)");

    // 2. error
    setLocale("de");
    mockGeTargetArch.mockRejectedValueOnce(new Error("unsupported-arch"));
    await store.loadReleases();
    expect(store.loadError).toBe("Diese Prozessorarchitektur wird nicht unterstützt.");
    setLocale("en");
    expect(store.loadError).toBe("This processor architecture is not supported.");

    // 3. install-exists
    setLocale("de");
    store.releases = [release];
    mockInstallGeProton.mockRejectedValueOnce(new Error("tool-already-exists: target"));
    store.queueInstall(release);
    await vi.waitFor(() => expect(store.jobs[release.tag]).toBeUndefined());
    expect(store.loadError).toBe("GE-Proton9-27 ist bereits installiert.");
    setLocale("en");
    expect(store.loadError).toBe("GE-Proton9-27 is already installed.");

    // 4. install-failed
    setLocale("de");
    mockInstallGeProton.mockRejectedValueOnce(new Error("unreadable: install"));
    store.queueInstall(release);
    await vi.waitFor(() => expect(store.jobs[release.tag]).toBeUndefined());
    expect(store.loadError).toBe("install GE-Proton9-27 fehlgeschlagen: unlesbar");
    setLocale("en");
    expect(store.loadError).toBe("install GE-Proton9-27 failed: unreadable");
  });

  it("aktualisiert removeError für steam-running und andere Fehlercodes reaktiv bei Sprachwechsel (de -> en)", async () => {
    const store = useProtonStore();

    vi.mocked(tauriPorts.system.prepareDelete).mockRejectedValueOnce(new Error("steam-running"));
    await store.remove(customTool("GE-Proton9-27", { sizeBytes: 1000 }));
    expect(store.removeError).toBe(
      "löschen abgelehnt: steam läuft. steam beenden und erneut versuchen.",
    );
    setLocale("en");
    expect(store.removeError).toBe("delete refused: Steam is running. Quit Steam and retry.");

    setLocale("de");
    vi.mocked(tauriPorts.system.prepareDelete).mockRejectedValueOnce({ code: "permission-denied" });
    await store.remove(customTool("GE-Proton9-27", { sizeBytes: 1000 }));
    expect(store.removeError).toBe(
      t("proton.removeFailed", { msg: formatError("permission-denied") }),
    );
    expect(store.removeError).toBe(
      "löschen fehlgeschlagen: Dateirechte verweigern den Schreibvorgang.",
    );
    setLocale("en");
    expect(store.removeError).toBe(
      t("proton.removeFailed", { msg: formatError("permission-denied") }),
    );
    expect(store.removeError).toBe("delete failed: File permissions deny writing.");
  });
});
