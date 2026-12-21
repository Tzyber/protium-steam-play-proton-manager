// @vitest-environment happy-dom
// Das Composable hat genau einen Aufrufer (Drawer), aber eigene Logik: sechs
// Fehlercodes werden auf i18n-Keys abgebildet, `disabledReason` leitet sich aus
// Scan-Status und Startoptionen ab, und eine überholte Anfrage darf ihr
// Ergebnis nicht eintragen. Genau das prüft diese Datei direkt.

import { createPinia, setActivePinia } from "pinia";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { nextTick, type Ref, ref } from "vue";
import { ProtiumError } from "../../src/core/errors";
import type { Game } from "../../src/core/types";

const { mockOpenPrefixFolder } = vi.hoisted(() => ({
  mockOpenPrefixFolder: vi.fn<(library: string, appId: number) => Promise<void>>(async () => {}),
}));

vi.mock("../../src/core/adapters/tauri", async () => {
  const { fakePorts } = await import("../support/fakePorts");
  return {
    tauriPorts: fakePorts({ system: { openPrefixFolder: mockOpenPrefixFolder } }),
  };
});

import { usePrefixOpen } from "../../src/ui/composables/usePrefixOpen";
import { type Key, setLocale, t } from "../../src/ui/i18n";
import { useScanStore } from "../../src/ui/stores/scanStore";
import { game as makeGame, scanResult } from "../support/factories";

function game(overrides: Partial<Game> = {}): Game {
  return makeGame({ appId: 42, library: "/library", ...overrides });
}

beforeEach(() => {
  setActivePinia(createPinia());
  setLocale("de");
  mockOpenPrefixFolder.mockReset();
  mockOpenPrefixFolder.mockResolvedValue();
});

describe("usePrefixOpen, disabledReason", () => {
  it("sperrt ohne scan-ergebnis und während des scans", () => {
    const g = ref(game()) as Ref<Game | null>;
    const { disabledReason } = usePrefixOpen(g, ref(false));
    expect(disabledReason.value).toBe("drawer.prefixScanPending");

    const scan = useScanStore();
    scan.status = "scanning";
    scan.result = scanResult({ launchConfigStatus: "available" });
    expect(disabledReason.value).toBe("drawer.prefixScanPending");
  });

  it("sperrt während eines laufenden speichervorgangs", () => {
    const scan = useScanStore();
    scan.status = "done";
    scan.result = scanResult({ launchConfigStatus: "available" });

    const { disabledReason } = usePrefixOpen(ref<Game | null>(game()), ref(true));
    expect(disabledReason.value).toBe("drawer.prefixSaving");
  });

  it("sperrt bei nicht verfügbarer startoptionen-quelle", () => {
    const scan = useScanStore();
    scan.status = "done";
    scan.result = scanResult({ launchConfigStatus: "unreadable" });

    const { disabledReason } = usePrefixOpen(ref(game()) as Ref<Game | null>, ref(false));
    expect(disabledReason.value).toBe("drawer.prefixUnchecked");
  });

  it("sperrt bei externem compatdata-pfad in den startoptionen", () => {
    const scan = useScanStore();
    scan.status = "done";
    scan.result = scanResult({ launchConfigStatus: "available" });

    const g = ref(
      game({ launchOptions: "STEAM_COMPAT_DATA_PATH=/mnt/other/prefix %command%" }),
    ) as Ref<Game | null>;
    const { disabledReason } = usePrefixOpen(g, ref(false));
    expect(disabledReason.value).toBe("drawer.prefixExternal");
  });

  it("gibt frei, wenn quelle, scan und startoptionen stimmen", () => {
    const scan = useScanStore();
    scan.status = "done";
    scan.result = scanResult({ launchConfigStatus: "available" });

    const { disabledReason } = usePrefixOpen(ref(game()) as Ref<Game | null>, ref(false));
    expect(disabledReason.value).toBeNull();
  });
});

describe("usePrefixOpen, open", () => {
  function ready(): { g: Ref<Game | null> } {
    const scan = useScanStore();
    scan.status = "done";
    scan.result = scanResult({ launchConfigStatus: "available" });
    return { g: ref(game()) as Ref<Game | null> };
  }

  it("öffnet den prefix-ordner des sichtbaren spiels und meldet geöffnet", async () => {
    const { g } = ready();
    const { state, errorKey, open } = usePrefixOpen(g, ref(false));

    await open();

    expect(mockOpenPrefixFolder).toHaveBeenCalledWith("/library", 42);
    expect(state.value).toBe("opened");
    expect(errorKey.value).toBe("drawer.prefixBlocked");
  });

  it("tut nichts, wenn der start gesperrt ist", async () => {
    const scan = useScanStore();
    scan.status = "idle";
    scan.result = null;
    const { state, open } = usePrefixOpen(ref(game()) as Ref<Game | null>, ref(false));

    await open();

    expect(mockOpenPrefixFolder).not.toHaveBeenCalled();
    expect(state.value).toBe("idle");
  });

  const BACKEND_ERROR_CASES = [
    ["external-target", "drawer.prefixExternal"],
    ["unchecked", "drawer.prefixUnchecked"],
    ["not-found", "drawer.prefixNotFound"],
    ["unreadable", "drawer.prefixUnreadable"],
    // "blocked" ist bewusst derselbe key wie der fallback
    ["blocked", "drawer.prefixBlocked"],
    ["handler-unavailable", "drawer.prefixHandlerUnavailable"],
  ] as const;

  async function expectOpenFailure(reason: unknown, expected: Key): Promise<void> {
    const { g } = ready();
    mockOpenPrefixFolder.mockRejectedValue(reason);
    const { state, errorKey, open } = usePrefixOpen(g, ref(false));

    await open();

    expect(state.value).toBe("failed");
    expect(errorKey.value).toBe(expected);
    // der key muss ein echter i18n-text sein, kein platzhalter
    expect(t(errorKey.value)).not.toBe(errorKey.value);
  }

  // tauri rejectet als strukturiertes AppError-objekt { code, detail } (kein Error-objekt)
  it.each(BACKEND_ERROR_CASES)("bildet AppError { code: %s } auf %s ab", async (code, expected) => {
    await expectOpenFailure({ code }, expected);
    await expectOpenFailure({ code, detail: "" }, expected);
  });

  it.each(BACKEND_ERROR_CASES)(
    "bildet AppError { code: %s, detail } auf %s ab",
    async (code, expected) => {
      await expectOpenFailure({ code, detail: "kontext" }, expected);
    },
  );

  // alt-/fallback-kompatibilität für rohe strings, Error- und ProtiumError-objekte
  it.each(BACKEND_ERROR_CASES)(
    "bildet rohen backend-fehlerstring %s (mit und ohne detail) auf %s ab",
    async (code, expected) => {
      await expectOpenFailure(code, expected);
      await expectOpenFailure(`${code}: kontext`, expected);
    },
  );

  it.each(BACKEND_ERROR_CASES)(
    "bildet Error-objekt %s (mit und ohne detail) auf %s ab",
    async (code, expected) => {
      await expectOpenFailure(new Error(code), expected);
      await expectOpenFailure(new Error(`${code}: detail`), expected);
    },
  );

  it("bildet ProtiumError auf den zugehörigen key ab", async () => {
    await expectOpenFailure(
      new ProtiumError("not-found", "not-found", "not-found"),
      "drawer.prefixNotFound",
    );
    await expectOpenFailure(
      new ProtiumError("blocked", "external-target", "external-target"),
      "drawer.prefixExternal",
    );
    await expectOpenFailure(
      new ProtiumError("blocked", "unchecked", "unchecked"),
      "drawer.prefixUnchecked",
    );
  });

  it("fällt bei unbekanntem AppError-code, plain Error oder fehlertext auf die generische meldung zurück", async () => {
    await expectOpenFailure({ code: "irgendwas" }, "drawer.prefixBlocked");
    await expectOpenFailure(new Error("irgendwas"), "drawer.prefixBlocked");
    await expectOpenFailure(
      Object.assign(new Error("irgendwas"), { code: "not-found" }),
      "drawer.prefixBlocked",
    );
    await expectOpenFailure("irgendwas anderes", "drawer.prefixBlocked");
  });

  it("verwirft das ergebnis einer überholten anfrage", async () => {
    const { g } = ready();
    let reject: (reason?: unknown) => void = () => undefined;
    mockOpenPrefixFolder.mockImplementation(
      () =>
        new Promise<void>((_resolve, rejectFn) => {
          reject = rejectFn;
        }),
    );
    const { state, open } = usePrefixOpen(g, ref(false));

    const pending = open();
    expect(state.value).toBe("opening");
    // spielwechsel während der anfrage: die antwort gehört nicht mehr hierher
    g.value = game({ appId: 43 });
    await nextTick();
    reject("not-found");
    await pending;

    expect(state.value).toBe("idle");
  });

  // 4.8: der kontextwechsel läuft über sameContext, nicht über einen
  // JSON-String. A/B/A muss die offene anfrage weiterhin dauerhaft ungültig
  // machen — auch wenn A danach wieder dem ausgangszustand gleicht.
  it("A/B/A invalidiert die offene anfrage weiterhin", async () => {
    const { g } = ready();
    let reject: (reason?: unknown) => void = () => undefined;
    mockOpenPrefixFolder.mockImplementation(
      () =>
        new Promise<void>((_resolve, rejectFn) => {
          reject = rejectFn;
        }),
    );
    const { state, open } = usePrefixOpen(g, ref(false));

    const pending = open();
    expect(state.value).toBe("opening");
    g.value = game({ appId: 43 });
    g.value = game({ appId: 42 });
    reject("not-found");
    await pending;

    expect(state.value).toBe("idle");
  });

  // gegenrichtung: ein neues spielobjekt mit gleichen kontextfeldern ist kein
  // wechsel und darf eine laufende anfrage nicht verwerfen.
  it("verwirft die anfrage nicht, wenn die kontextfelder gleich bleiben", async () => {
    const { g } = ready();
    const { state, open } = usePrefixOpen(g, ref(false));
    mockOpenPrefixFolder.mockImplementation(async () => {
      // gleiche fachliche werte, nur eine neue objektidentität (rescan)
      g.value = game({ appId: 42, name: "anderer name" });
      await nextTick();
    });

    await open();

    expect(state.value).toBe("opened");
  });

  it("ignoriert einen zweiten start, solange der erste läuft", async () => {
    const { g } = ready();
    let resolve: () => void = () => undefined;
    mockOpenPrefixFolder.mockImplementation(
      () =>
        new Promise<void>((resolveFn) => {
          resolve = resolveFn;
        }),
    );
    const { open } = usePrefixOpen(g, ref(false));

    const first = open();
    await open();
    expect(mockOpenPrefixFolder).toHaveBeenCalledTimes(1);

    resolve();
    await first;
  });
});
