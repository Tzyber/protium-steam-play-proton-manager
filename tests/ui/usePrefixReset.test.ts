// @vitest-environment happy-dom

import { createPinia, setActivePinia } from "pinia";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { effectScope, nextTick, type Ref, ref } from "vue";
import type { DeleteResult, PendingDeleteInfo, PrepareDeleteRequest } from "../../src/core/ports";
import type { Game } from "../../src/core/types";

const { mockPrepareDelete, mockExecuteDelete, mockCancelDelete } = vi.hoisted(() => ({
  mockPrepareDelete: vi.fn<(req: PrepareDeleteRequest) => Promise<PendingDeleteInfo>>(),
  mockExecuteDelete: vi.fn<(token: string) => Promise<DeleteResult>>(),
  mockCancelDelete: vi.fn<(token: string) => Promise<void>>(),
}));

vi.mock("../../src/core/adapters/tauri", async () => {
  const { fakePorts } = await import("../support/fakePorts");
  return {
    tauriPorts: fakePorts({
      system: {
        prepareDelete: mockPrepareDelete,
        executeDelete: mockExecuteDelete,
        cancelDelete: mockCancelDelete,
      },
    }),
  };
});

import { usePrefixReset } from "../../src/ui/composables/usePrefixReset";
import { formatError } from "../../src/ui/formatError";
import { setLocale, t } from "../../src/ui/i18n";
import { useConfirmStore } from "../../src/ui/stores/confirmStore";
import { useScanStore } from "../../src/ui/stores/scanStore";
import { deferred, game as makeGame, scanResult } from "../support/factories";

function game(overrides: Partial<Game> = {}): Game {
  return makeGame({ appId: 620, name: "Portal 2", library: "/library", ...overrides });
}

function readyScan(overrides: Parameters<typeof scanResult>[0] = {}) {
  const scan = useScanStore();
  scan.status = "done";
  scan.result = scanResult({
    steamRoot: "/steam",
    libraries: ["/library"],
    launchConfigStatus: "available",
    games: [game()],
    ...overrides,
  });
  scan.prefixMetaStatus = "ready";
  scan.prefixMetaByAppId = {
    620: { appId: 620, library: "/library", state: "ok", version: "9.0" },
  };
  return scan;
}

beforeEach(() => {
  setActivePinia(createPinia());
  setLocale("de");
  mockPrepareDelete.mockReset();
  mockExecuteDelete.mockReset();
  mockCancelDelete.mockReset();
  mockPrepareDelete.mockImplementation(async (req) => ({
    token: `tok-${req.path}`,
    expiresAt: Date.now() + 300_000,
    targetType: req.targetType,
    targetPath: req.path,
    consequences: [
      {
        path: req.path,
        action: "trash",
        description: "backend text",
        affectedAppIds: [620],
      },
    ],
  }));
  mockExecuteDelete.mockResolvedValue({ deletedPath: "/library/steamapps/compatdata/620" });
  mockCancelDelete.mockResolvedValue(undefined);
});

describe("usePrefixReset (F6)", () => {
  it("sperrt bei STEAM_COMPAT_DATA_PATH, unlesbarer launch-config, laufendem scan oder save", async () => {
    const scan = readyScan();
    const saving = ref(false);
    const g = ref(
      game({ launchOptions: "STEAM_COMPAT_DATA_PATH=/mnt/custom %command%" }),
    ) as Ref<Game | null>;

    const external = usePrefixReset(g, saving, vi.fn());
    expect(external.disabledReason.value).toBe("drawer.prefixExternal");
    await external.reset();
    expect(mockPrepareDelete).not.toHaveBeenCalled();

    g.value = game({ launchOptions: "" });
    scan.result = scanResult({ steamRoot: "/steam", launchConfigStatus: "unreadable" });
    expect(external.disabledReason.value).toBe("drawer.prefixUnchecked");

    scan.result = scanResult({ steamRoot: "/steam", launchConfigStatus: "available" });
    saving.value = true;
    expect(external.disabledReason.value).toBe("drawer.prefixSaving");

    saving.value = false;
    scan.status = "scanning";
    expect(external.disabledReason.value).toBe("drawer.prefixScanPending");
  });

  it("führt prepare -> INV-6-Bestätigung -> execute aus und aktualisiert callbacks in DE & EN", async () => {
    for (const locale of ["de", "en"] as const) {
      setLocale(locale);
      const scan = readyScan();
      const onAfterReset = vi.fn();
      const g = ref(game()) as Ref<Game | null>;
      const { state, errorMessage, reset } = usePrefixReset(g, ref(false), onAfterReset);

      await reset();

      expect(mockPrepareDelete).toHaveBeenCalledWith({
        targetType: "gamePrefix",
        path: "/library/steamapps/compatdata/620",
        steamRoot: "/steam",
      });

      const pending = useConfirmStore().pending;
      expect(pending?.title).toBe(t("drawer.prefixResetConfirmTitle"));
      expect(pending?.confirmLabel).toBe(t("drawer.prefixResetConfirmAction"));
      // Alle vier Pflichtpunkte der Bestätigung prüfen
      expect(pending?.message).toContain("drive_c/users/steamuser");
      expect(pending?.message).toContain("Steam Cloud");
      expect(pending?.message).toMatch(/Proton/);
      expect(pending?.message).toMatch(/neues Prefix|fresh prefix/i);
      expect(pending?.message).toContain(
        locale === "de" ? "Cleanup -> Papierkorb" : "Cleanup -> Trash",
      );

      await useConfirmStore().confirm();

      expect(mockExecuteDelete).toHaveBeenCalledWith("tok-/library/steamapps/compatdata/620");
      expect(state.value).toBe("done");
      expect(errorMessage.value).toBeNull();
      expect(onAfterReset).toHaveBeenCalledExactlyOnceWith(620, "/library", scan.scanGeneration);

      mockPrepareDelete.mockClear();
      mockExecuteDelete.mockClear();
    }
  });

  it("bricht im dialog sauber ab und gibt das token per cancelDelete frei", async () => {
    readyScan();
    const onAfterReset = vi.fn();
    const { state, reset } = usePrefixReset(
      ref(game()) as Ref<Game | null>,
      ref(false),
      onAfterReset,
    );

    await reset();
    expect(state.value).toBe("resetting");

    useConfirmStore().cancel();
    await nextTick();

    expect(mockCancelDelete).toHaveBeenCalledWith("tok-/library/steamapps/compatdata/620");
    expect(mockExecuteDelete).not.toHaveBeenCalled();
    expect(onAfterReset).not.toHaveBeenCalled();
    expect(state.value).toBe("idle");
  });

  it.each(["not-found", "steam-running", "blocked"])(
    "zeigt übersetzte fehlermeldung ohne rohtext für %s (prepare & execute)",
    async (code) => {
      readyScan();
      const g = ref(game()) as Ref<Game | null>;
      const { state, errorMessage, reset } = usePrefixReset(g, ref(false), vi.fn());

      mockPrepareDelete.mockRejectedValueOnce({ code, detail: "/secret/raw-path" });
      await reset();

      expect(state.value).toBe("failed");
      expect(errorMessage.value).toBe(formatError(code));
      expect(errorMessage.value).not.toContain("/secret/raw-path");

      // Execute-Fehlerfall
      mockExecuteDelete.mockRejectedValueOnce({ code, detail: "/secret/raw-exec" });
      await reset();
      await useConfirmStore().confirm();

      expect(state.value).toBe("failed");
      expect(errorMessage.value).toBe(formatError(code));
      expect(errorMessage.value).not.toContain("/secret/raw-exec");
    },
  );

  it("vermeidet resetting-deadlock wenn confirm reserviert oder busy ist", async () => {
    readyScan();
    const confirm = useConfirmStore();
    const held = confirm.reserve();
    expect(held).not.toBeNull();
    const reserveSpy = vi.spyOn(confirm, "reserve");

    const { state, reset } = usePrefixReset(ref(game()) as Ref<Game | null>, ref(false), vi.fn());
    await reset();

    expect(reserveSpy).toHaveBeenCalledTimes(1);
    expect(state.value).toBe("idle");
    expect(mockPrepareDelete).not.toHaveBeenCalled();

    if (held !== null) confirm.release(held);
    confirm.busy = true;
    await reset();
    expect(reserveSpy).toHaveBeenCalledTimes(2);
    expect(state.value).toBe("idle");
    expect(mockPrepareDelete).not.toHaveBeenCalled();
    confirm.busy = false;
  });

  it("aktualisiert errorMessage reaktiv bei Sprachwechsel (de -> en)", async () => {
    setLocale("de");
    readyScan();
    const g = ref(game()) as Ref<Game | null>;
    const { state, errorMessage, reset } = usePrefixReset(g, ref(false), vi.fn());

    mockPrepareDelete.mockRejectedValueOnce({ code: "steam-running" });
    await reset();

    expect(state.value).toBe("failed");
    expect(errorMessage.value).toBe(
      "Steam läuft gerade. Bitte Steam beenden, um Änderungen vorzunehmen.",
    );

    setLocale("en");
    expect(errorMessage.value).toBe(
      "Steam is currently running. Please close Steam before making changes.",
    );
  });

  it("bricht offene bestätigung bei kontextwechsel ab ohne executeDelete auszuführen", async () => {
    readyScan();
    const g = ref(game()) as Ref<Game | null>;
    const onAfterReset = vi.fn();
    const { state, reset } = usePrefixReset(g, ref(false), onAfterReset);

    await reset();
    expect(useConfirmStore().pending).not.toBeNull();
    expect(state.value).toBe("resetting");

    g.value = game({ launchOptions: "STEAM_COMPAT_DATA_PATH=/custom %command%" });
    expect(state.value).toBe("idle");

    await useConfirmStore().confirm();
    expect(mockExecuteDelete).not.toHaveBeenCalled();
    expect(mockCancelDelete).toHaveBeenCalledWith("tok-/library/steamapps/compatdata/620");
    expect(onAfterReset).not.toHaveBeenCalled();
    expect(useConfirmStore().reserved).toBe(false);
  });

  it("invalidiert laufendes prepareDelete bei effectScope.stop() (unmount)", async () => {
    readyScan();
    const pendingPrepare = deferred<PendingDeleteInfo>();
    mockPrepareDelete.mockReturnValueOnce(pendingPrepare.promise);
    const scope = effectScope();
    let api!: ReturnType<typeof usePrefixReset>;
    scope.run(() => {
      api = usePrefixReset(ref(game()) as Ref<Game | null>, ref(false), vi.fn());
    });

    const runningReset = api.reset();
    scope.stop();
    pendingPrepare.resolve({
      token: "tok-unmount",
      expiresAt: Date.now() + 300_000,
      targetType: "gamePrefix",
      targetPath: "/library/steamapps/compatdata/620",
      consequences: [],
    });
    await runningReset;

    expect(mockCancelDelete).toHaveBeenCalledExactlyOnceWith("tok-unmount");
    expect(useConfirmStore().pending).toBeNull();
    expect(useConfirmStore().reserved).toBe(false);
  });

  it("reagiert im watch(context) auf alle kontextfelder, A/B/A im selben tick und setzt done/failed zurück", async () => {
    const contextMutations: Array<{
      name: string;
      mutate: (
        g: Ref<Game | null>,
        scan: ReturnType<typeof useScanStore>,
        saving: Ref<boolean>,
      ) => void;
    }> = [
      {
        name: "appId",
        mutate: (g) => {
          g.value = game({ appId: 730 });
        },
      },
      {
        name: "library",
        mutate: (g) => {
          g.value = game({ library: "/other-lib" });
        },
      },
      {
        name: "launchOptions",
        mutate: (g) => {
          g.value = game({ launchOptions: "-novid" });
        },
      },
      {
        name: "scanGeneration",
        mutate: (_g, scan) => {
          scan.scanGeneration += 1;
        },
      },
      {
        name: "status",
        mutate: (_g, scan) => {
          scan.status = "scanning";
        },
      },
      {
        name: "launchConfigStatus",
        mutate: (_g, scan) => {
          scan.result = scanResult({
            steamRoot: "/steam",
            libraries: ["/library"],
            launchConfigStatus: "unreadable",
          });
        },
      },
      {
        name: "saving",
        mutate: (_g, _scan, saving) => {
          saving.value = true;
        },
      },
    ];

    for (const { name, mutate } of contextMutations) {
      setActivePinia(createPinia());
      mockPrepareDelete.mockReset();
      mockCancelDelete.mockReset().mockResolvedValue(undefined);
      const scan = readyScan();
      const g = ref(game()) as Ref<Game | null>;
      const saving = ref(false);
      const pendingPrepare = deferred<PendingDeleteInfo>();
      mockPrepareDelete.mockReturnValueOnce(pendingPrepare.promise);

      const { state, reset } = usePrefixReset(g, saving, vi.fn());
      const running = reset();
      mutate(g, scan, saving);
      expect(state.value, `feld ${name}`).toBe("idle");

      pendingPrepare.resolve({
        token: `tok-stale-${name}`,
        expiresAt: Date.now() + 300_000,
        targetType: "gamePrefix",
        targetPath: "/library/steamapps/compatdata/620",
        consequences: [],
      });
      await running;
      expect(mockCancelDelete, `feld ${name}`).toHaveBeenCalledExactlyOnceWith(`tok-stale-${name}`);
    }

    // A/B/A im selben Tick invalidiert weiterhin; reine name-änderung ohne kontextfeldwechsel nicht
    setActivePinia(createPinia());
    mockPrepareDelete.mockReset();
    mockCancelDelete.mockReset().mockResolvedValue(undefined);
    readyScan();
    const gAba = ref(game()) as Ref<Game | null>;
    const pendingAba = deferred<PendingDeleteInfo>();
    mockPrepareDelete.mockReturnValueOnce(pendingAba.promise);
    const { state: abaState, reset: abaReset } = usePrefixReset(gAba, ref(false), vi.fn());
    const runningAba = abaReset();
    gAba.value = game({ appId: 730 });
    gAba.value = game({ appId: 620 });
    expect(abaState.value).toBe("idle");
    pendingAba.resolve({
      token: "tok-aba",
      expiresAt: Date.now() + 300_000,
      targetType: "gamePrefix",
      targetPath: "/library/steamapps/compatdata/620",
      consequences: [],
    });
    await runningAba;
    expect(mockCancelDelete).toHaveBeenCalledExactlyOnceWith("tok-aba");

    // Reine Objektidentitätsänderung (nur `name`) bricht done/failed nicht ab; echter Wechsel setzt done/failed -> idle
    mockPrepareDelete.mockReset().mockResolvedValue({
      token: "tok-620",
      expiresAt: Date.now() + 300_000,
      targetType: "gamePrefix",
      targetPath: "/library/steamapps/compatdata/620",
      consequences: [],
    });
    await abaReset();
    await useConfirmStore().confirm();
    expect(abaState.value).toBe("done");
    gAba.value = game({ appId: 620, name: "Portal 2 Umbenannt" });
    await nextTick();
    expect(abaState.value).toBe("done");
    gAba.value = game({ appId: 730 });
    expect(abaState.value).toBe("idle");

    mockPrepareDelete.mockRejectedValueOnce({ code: "blocked", detail: "/raw" });
    await abaReset();
    expect(abaState.value).toBe("failed");
    gAba.value = game({ appId: 620 });
    expect(abaState.value).toBe("idle");
  });
});
