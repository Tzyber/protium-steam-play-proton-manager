// T-08: gemeinsame mock-preamble, reaktive store-stubs und helfer der
// GameDetailDrawer-Tests. MUSS vor den Komponenten-/Store-Importen geladen
// werden (wie tests/support/cleanupStoreMocks.ts), sonst greifen die vi.mock-
// Aufrufe zu spät.
import { mount } from "@vue/test-utils";
import { vi } from "vitest";
import { reactive } from "vue";
import type { FootprintPart, GameFootprint } from "../../src/core/footprint";
import type { WriteResult } from "../../src/core/ports";
import type { PrefixDriftResult } from "../../src/core/prefixDrift";
import type { ProtonCheck } from "../../src/core/protoncheck";
import type { CleanupCoverageState } from "../../src/core/scan/coverage";
import type { ScanResult } from "../../src/core/types";
import { setLocale } from "../../src/ui/i18n";
import type { PrefixMetaLoadStatus } from "../../src/ui/stores/scanStore";

const {
  scanState: rawScanState,
  uiState: rawUiState,
  configState,
  cleanupState: rawCleanupState,
  confirmState: rawConfirmState,
  measureGameFootprintMock,
} = vi.hoisted(() => ({
  scanState: {
    result: null as ScanResult | null,
    protonChecks: [] as ProtonCheck[],
    prefixDrifts: {} as Record<number, PrefixDriftResult>,
    prefixMetaStatus: "idle" as PrefixMetaLoadStatus,
    status: "done" as "idle" | "scanning" | "done" | "not-found" | "error",
    scanGeneration: 1,
    protonDbRemaining: 0,
    markPrefixMissing: vi.fn(),
  },
  uiState: {
    selectedAppId: 42 as number | null,
    inertMain: false,
    explanationCount: 0,
    closeGame: vi.fn(),
    showNotification: vi.fn(),
    openExplanation: vi.fn(),
    closeExplanation: vi.fn(),
  },
  configState: {
    saveLaunchOptions: vi.fn(async (): Promise<WriteResult> => "unchanged"),
    saveCompatTool: vi.fn(async (): Promise<WriteResult> => "unchanged"),
    saveGlobalDefaultCompatTool: vi.fn(async (): Promise<WriteResult> => "unchanged"),
  },
  cleanupState: {
    scanning: false,
    trashScanning: false,
    prefixUnavailable: false,
    shaderUnavailable: false,
    trashUnavailable: false,
    coverageState: "unchecked" as CleanupCoverageState,
    incompleteDeletions: [] as { type: string }[],
    incompleteDeletionsUnreadable: [] as string[],
    scanTrash: vi.fn(async () => {}),
  },
  confirmState: {
    pending: null as { title: string; message: string; confirmLabel?: string } | null,
    busy: false,
    reserved: false,
    reserve: vi.fn(() => 1),
    release: vi.fn(() => true),
    ask: vi.fn(() => true),
    cancel: vi.fn(),
    confirm: vi.fn(async () => {}),
  },
  measureGameFootprintMock: vi.fn(),
}));
const scanState = reactive(rawScanState);
const uiState = reactive(rawUiState);
const cleanupState = reactive(rawCleanupState);
const confirmState = reactive(rawConfirmState);

const mountedWrappers: { unmount: () => void }[] = [];

/** Setzt die geteilten Zustände beider Drawer-Testdateien auf den
 *  Ausgangsstand zurück (D-02); die identischen beforeEach-Blöcke liegen
 *  hier an einer Stelle. */
export function resetDrawerMocks(): void {
  for (const wrapper of mountedWrappers.splice(0)) wrapper.unmount();
  setLocale("de");
  uiState.selectedAppId = 42;
  uiState.inertMain = false;
  uiState.closeGame.mockReset();
  uiState.showNotification.mockReset();
  uiState.openExplanation.mockReset();
  uiState.closeExplanation.mockReset();
  scanState.result = null;
  scanState.protonChecks = [];
  scanState.prefixDrifts = {};
  scanState.prefixMetaStatus = "idle";
  scanState.status = "done";
  scanState.scanGeneration = 1;
  scanState.protonDbRemaining = 0;
  cleanupState.scanning = false;
  cleanupState.trashScanning = false;
  cleanupState.prefixUnavailable = false;
  cleanupState.shaderUnavailable = false;
  cleanupState.trashUnavailable = false;
  cleanupState.incompleteDeletions = [];
  cleanupState.incompleteDeletionsUnreadable = [];
  cleanupState.scanTrash.mockReset().mockResolvedValue(undefined);
  scanState.markPrefixMissing.mockReset();
  confirmState.pending = null;
  confirmState.busy = false;
  confirmState.reserved = false;
  confirmState.reserve.mockReset().mockReturnValue(1);
  confirmState.release.mockReset().mockReturnValue(true);
  confirmState.ask.mockReset().mockReturnValue(true);
  confirmState.cancel.mockReset();
  confirmState.confirm.mockReset().mockResolvedValue(undefined);
  measureGameFootprintMock.mockReset();
}

vi.mock("../../src/core/adapters/tauri", () => ({
  tauriPorts: {
    system: {
      openExternal: vi.fn(async () => {}),
      openPrefixFolder: vi.fn(async () => {}),
      prepareDelete: vi.fn(async () => ({
        token: "tok",
        expiresAt: Date.now() + 300_000,
        targetType: "gamePrefix",
        targetPath: "",
        consequences: [],
      })),
      executeDelete: vi.fn(async () => ({ deletedPath: "" })),
      cancelDelete: vi.fn(async () => {}),
    },
  },
}));
vi.mock("../../src/core/footprint", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../../src/core/footprint")>();
  return {
    ...actual,
    measureGameFootprint: measureGameFootprintMock,
  };
});
vi.mock("../../src/ui/stores/scanStore", () => ({
  useScanStore: () => scanState,
}));
vi.mock("../../src/ui/stores/uiStore", () => ({
  useUiStore: () => uiState,
}));
vi.mock("../../src/ui/stores/configStore", () => ({
  useConfigStore: () => configState,
}));
vi.mock("../../src/ui/stores/cleanupStore", () => ({
  useCleanupStore: () => cleanupState,
}));
vi.mock("../../src/ui/stores/confirmStore", () => ({
  useConfirmStore: () => confirmState,
}));
// async-fabriken mit dynamischem import: so liegen die stubs in einer datei,
// ohne dass hoisting von vi.mock ihre initialisierung überholen kann (N-1).
vi.mock("../../src/ui/composables/useCover", async () => ({
  useCover: (await import("./GameDetailDrawer.stubs")).useCoverStub,
}));
vi.mock("../../src/ui/components/PlayButton.vue", async () => ({
  default: (await import("./GameDetailDrawer.stubs")).playButtonStub,
}));
vi.mock("../../src/ui/components/SelectBox.vue", async () => ({
  default: (await import("./GameDetailDrawer.stubs")).selectBoxStub,
}));
vi.mock("../../src/ui/components/TierBadge.vue", async () => ({
  default: (await import("./GameDetailDrawer.stubs")).tierBadgeStub,
}));

import GameDetailDrawer from "../../src/ui/components/GameDetailDrawer.vue";
import { routeQueriesToBody } from "../support/dom";
import { game as makeGame, scanResult } from "../support/factories";

export function footprint(
  overrides: {
    gameInstall?: FootprintPart;
    compatdata?: FootprintPart;
    shadercache?: FootprintPart;
    summary?: GameFootprint["summary"];
    externalCompatdata?: boolean;
    compatdataNotChecked?: boolean;
  } = {},
): GameFootprint {
  return {
    gameInstall: overrides.gameInstall ?? { status: "measured", sizeBytes: 10 },
    compatdata: overrides.compatdata ?? { status: "measured", sizeBytes: 20 },
    shadercache: overrides.shadercache ?? { status: "measured", sizeBytes: 30 },
    summary: overrides.summary ?? { status: "complete", sizeBytes: 60 },
    externalCompatdata: overrides.externalCompatdata ?? false,
    compatdataNotChecked: overrides.compatdataNotChecked ?? false,
  };
}

export function result(
  compatConfigStatus: ScanResult["compatConfigStatus"],
  compatToolSource: ScanResult["games"][number]["compatToolSource"],
  compatTool: string,
  defaultCompatTool: string | null,
  options: {
    appId?: number;
    library?: string;
    installdir?: string;
    launchOptions?: string;
    launchConfigStatus?: ScanResult["launchConfigStatus"];
  } = {},
): ScanResult {
  const appId = options.appId ?? 42;
  return scanResult({
    games: [
      makeGame({
        appId,
        library: options.library ?? "/home/u/.steam",
        installdir: options.installdir ?? `game-${appId}`,
        compatTool,
        compatToolSource,
        protonDb: { tier: "gold", confidence: "strong" },
        launchOptions: options.launchOptions,
      }),
    ],
    defaultCompatTool,
    compatConfigStatus,
    launchConfigStatus: options.launchConfigStatus ?? "available",
  });
}

export function mountDrawer(scanResult: ScanResult, reasons: ProtonCheck["reasons"] = []) {
  scanState.result = scanResult;
  scanState.protonChecks = [{ appId: scanResult.games[0]?.appId ?? 42, reasons }];
  const wrapper = mount(GameDetailDrawer, { attachTo: document.body });
  mountedWrappers.push(wrapper);
  routeQueriesToBody(wrapper);
  return wrapper;
}

export { configState, measureGameFootprintMock, scanState, uiState };
