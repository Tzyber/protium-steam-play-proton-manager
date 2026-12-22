// @vitest-environment happy-dom

import { flushPromises, mount } from "@vue/test-utils";
import { createPinia, setActivePinia } from "pinia";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type {
  CompatToolBulkEntry,
  ConfigBackupEntry,
  ConfigBackupValues,
  LaunchOptionsBulkEntry,
  WriteResult,
} from "../../src/core/ports";
import { deferred, game, scanResult } from "../support/factories";

const mockReadConfigBackupValues = vi.hoisted(() =>
  vi.fn<(fileName: string) => Promise<ConfigBackupValues>>(async () => ({
    kind: "config",
    globalDefault: null,
    compatMappings: {},
  })),
);
const mockSaveCompatToolsBulk = vi.hoisted(() =>
  vi.fn<(steamRoot: string, entries: CompatToolBulkEntry[]) => Promise<WriteResult>>(
    async () => "written",
  ),
);
const mockSaveLaunchOptionsBulk = vi.hoisted(() =>
  vi.fn<
    (
      steamRoot: string,
      accountId: string,
      entries: LaunchOptionsBulkEntry[],
    ) => Promise<WriteResult>
  >(async () => "written"),
);
const mockSaveGlobalDefaultCompatTool = vi.hoisted(() =>
  vi.fn<(steamRoot: string, toolName: string | null) => Promise<WriteResult>>(
    async () => "written",
  ),
);
const mockCacheSet = vi.hoisted(() => vi.fn(async () => {}));
const mockCacheGet = vi.hoisted(() => vi.fn(async () => null));
const mockLogDiagnostic = vi.hoisted(() => vi.fn(async () => {}));

vi.mock("../../src/core/adapters/tauri", async () => {
  const { fakePorts } = await import("../support/fakePorts");
  return {
    tauriPorts: fakePorts({
      cache: {
        get: mockCacheGet,
        set: mockCacheSet,
      },
      system: {
        readConfigBackupValues: mockReadConfigBackupValues,
        saveCompatToolsBulk: mockSaveCompatToolsBulk,
        saveLaunchOptionsBulk: mockSaveLaunchOptionsBulk,
        saveGlobalDefaultCompatTool: mockSaveGlobalDefaultCompatTool,
        logDiagnostic: mockLogDiagnostic,
      },
    }),
  };
});

import { SteamRunningError } from "../../src/core/errors";
import BackupRestoreDialog from "../../src/ui/components/BackupRestoreDialog.vue";
import { formatError } from "../../src/ui/formatError";
import { setLocale, t } from "../../src/ui/i18n";
import { useConfirmStore } from "../../src/ui/stores/confirmStore";
import { useScanStore } from "../../src/ui/stores/scanStore";
import { useUiStore } from "../../src/ui/stores/uiStore";

const configEntry = (overrides: Partial<ConfigBackupEntry> = {}): ConfigBackupEntry => ({
  fileName: "config-620-1700000000.vdf",
  kind: "config",
  targetId: "620",
  timestampMs: 1_700_000_000_000,
  sizeBytes: 1234,
  ...overrides,
});

const configValues = (
  overrides: Partial<Extract<ConfigBackupValues, { kind: "config" }>> = {},
): ConfigBackupValues => ({
  kind: "config",
  globalDefault: null,
  compatMappings: {},
  ...overrides,
});

// Der Dialog rendert per `<Teleport to="body">`; die Abfragen laufen deshalb
// über document.body (siehe tests/support/dom.ts, BulkConfigDialog-Tests).
function element<T extends HTMLElement>(selector: string): T {
  const found = document.body.querySelector<T>(selector);
  if (!found) throw new Error(`element nicht gefunden: ${selector}`);
  return found;
}

async function setChecked(selector: string, value: boolean): Promise<void> {
  element<HTMLInputElement>(selector).checked = value;
  element<HTMLInputElement>(selector).dispatchEvent(new Event("change", { bubbles: true }));
  await flushPromises();
}

async function click(selector: string): Promise<void> {
  element<HTMLButtonElement>(selector).click();
  await flushPromises();
}

const mounted: { unmount: () => void }[] = [];
function mountDialog(backup: ConfigBackupEntry) {
  const wrapper = mount(BackupRestoreDialog, {
    props: { backup },
    attachTo: document.body,
  });
  mounted.push(wrapper);
  return wrapper;
}

afterEach(() => {
  for (const wrapper of mounted.splice(0)) wrapper.unmount();
  document.body.innerHTML = "";
});

describe("BackupRestoreDialog", () => {
  beforeEach(() => {
    setActivePinia(createPinia());
    setLocale("de");
    mockReadConfigBackupValues.mockReset();
    mockReadConfigBackupValues.mockResolvedValue(configValues());
    mockSaveCompatToolsBulk.mockReset();
    mockSaveCompatToolsBulk.mockResolvedValue("written");
    mockSaveLaunchOptionsBulk.mockReset();
    mockSaveLaunchOptionsBulk.mockResolvedValue("written");
    mockSaveGlobalDefaultCompatTool.mockReset();
    mockSaveGlobalDefaultCompatTool.mockResolvedValue("written");
    mockCacheGet.mockReset();
    mockCacheGet.mockResolvedValue(null);
    mockCacheSet.mockReset();
    mockCacheSet.mockResolvedValue(undefined);
    mockLogDiagnostic.mockReset();
    mockLogDiagnostic.mockResolvedValue(undefined);
    const scan = useScanStore();
    scan.result = scanResult({
      defaultCompatTool: null,
      steamUserId: "12345",
      games: [
        game({
          appId: 620,
          name: "Portal 2",
          compatTool: "GE-Proton9-27",
          compatToolSource: "explicit",
        }),
        game({
          appId: 730,
          name: "CS2",
          compatTool: "GE-Proton9-27",
          compatToolSource: "explicit",
        }),
      ],
    });
  });

  it("lädt die Backup-Werte beim Öffnen und zeigt nur abweichende Zeilen", async () => {
    mockReadConfigBackupValues.mockResolvedValue(
      configValues({
        globalDefault: "proton_experimental",
        compatMappings: { "620": "GE-Proton9-28", "730": "GE-Proton9-27" },
      }),
    );

    const wrapper = mountDialog(configEntry());
    await flushPromises();

    expect(mockReadConfigBackupValues).toHaveBeenCalledWith("config-620-1700000000.vdf");
    // 730 ist unverändert und fehlt; 620 weicht ab; der globale Standard weicht ab.
    expect(element('[data-testid="restore-check-620"]')).toBeTruthy();
    expect(document.body.querySelector('[data-testid="restore-check-730"]')).toBeNull();
    expect(element('[data-testid="restore-global"]')).toBeTruthy();
    expect(document.body.textContent).toContain("Portal 2");
    expect(document.body.textContent).toContain("GE-Proton9-27");
    expect(document.body.textContent).toContain("GE-Proton9-28");
    expect(wrapper.find('[role="dialog"]').exists()).toBe(false); // Teleport-Platzhalter
  });

  it("spielt nur angehakte Zeilen über das Bulk-Write-Gate zurück", async () => {
    mockReadConfigBackupValues.mockResolvedValue(
      configValues({ compatMappings: { "620": "GE-Proton9-28", "730": "GE-Proton9-26" } }),
    );

    const wrapper = mountDialog(configEntry());
    await flushPromises();
    await setChecked('[data-testid="restore-check-730"]', false);

    await click('[data-testid="restore-confirm"]');

    expect(mockSaveCompatToolsBulk).toHaveBeenCalledTimes(1);
    expect(mockSaveCompatToolsBulk).toHaveBeenCalledWith("/home/u/.steam", [
      { appId: 620, toolName: "GE-Proton9-28" },
    ]);
    expect(mockSaveGlobalDefaultCompatTool).not.toHaveBeenCalled();
    expect(wrapper.emitted("restored")).toEqual([[1]]);
  });

  it("übersetzt eine Mapping-Entfernung in toolName null", async () => {
    mockReadConfigBackupValues.mockResolvedValue(
      configValues({ compatMappings: { "730": "default" } }),
    );

    mountDialog(configEntry());
    await flushPromises();
    // 620 hat heute ein Mapping, das Backup nicht: auch eine Entfernung.
    await setChecked('[data-testid="restore-check-620"]', false);

    await click('[data-testid="restore-confirm"]');

    expect(mockSaveCompatToolsBulk).toHaveBeenCalledWith("/home/u/.steam", [
      { appId: 730, toolName: null },
    ]);
  });

  it("bestätigt den globalen Standard separat (INV-6) und schreibt ihn", async () => {
    mockReadConfigBackupValues.mockResolvedValue(
      configValues({ globalDefault: "GE-Proton9-20", compatMappings: { "620": "GE-Proton9-28" } }),
    );

    const wrapper = mountDialog(configEntry());
    await flushPromises();
    await setChecked('[data-testid="restore-check-620"]', false);
    await setChecked('[data-testid="restore-check-730"]', false);

    await click('[data-testid="restore-confirm"]');

    const confirm = useConfirmStore();
    expect(confirm.pending?.title).toBe(t("proton.defaultConfirmTitle"));
    // Während der Bestätigungsdialog offen ist, darf der Dialog dahinter nicht disabled/busy wirken.
    expect(element<HTMLButtonElement>('[data-testid="restore-confirm"]').disabled).toBe(false);
    expect(mockSaveGlobalDefaultCompatTool).not.toHaveBeenCalled();

    await confirm.confirm();
    await flushPromises();

    expect(mockSaveCompatToolsBulk).not.toHaveBeenCalled();
    expect(mockSaveGlobalDefaultCompatTool).toHaveBeenCalledWith("/home/u/.steam", "GE-Proton9-20");
    expect(wrapper.emitted("restored")).toEqual([[1]]);
  });

  it("bricht ohne Bestätigung ab und schreibt den globalen Standard nicht", async () => {
    mockReadConfigBackupValues.mockResolvedValue(configValues({ globalDefault: "GE-Proton9-20" }));

    const wrapper = mountDialog(configEntry());
    await flushPromises();
    await setChecked('[data-testid="restore-check-620"]', false);
    await setChecked('[data-testid="restore-check-730"]', false);

    await click('[data-testid="restore-confirm"]');

    const confirm = useConfirmStore();
    confirm.cancel();
    await flushPromises();

    expect(mockSaveCompatToolsBulk).not.toHaveBeenCalled();
    expect(mockSaveGlobalDefaultCompatTool).not.toHaveBeenCalled();
    expect(wrapper.emitted("restored")).toBeUndefined();
  });

  it("zählt Spiele und globalen Standard beim gemeinsamen Zurückspielen vollständig (B2)", async () => {
    mockReadConfigBackupValues.mockResolvedValue(
      configValues({
        globalDefault: "GE-Proton9-20",
        compatMappings: { "620": "GE-Proton9-28", "730": "GE-Proton9-27" },
      }),
    );

    const wrapper = mountDialog(configEntry());
    await flushPromises();

    await click('[data-testid="restore-confirm"]');
    await useConfirmStore().confirm();
    await flushPromises();

    expect(mockSaveCompatToolsBulk).toHaveBeenCalledWith("/home/u/.steam", [
      { appId: 620, toolName: "GE-Proton9-28" },
    ]);
    expect(mockSaveGlobalDefaultCompatTool).toHaveBeenCalledWith("/home/u/.steam", "GE-Proton9-20");
    expect(wrapper.emitted("restored")).toEqual([[2]]);
  });

  it("meldet Teilfehler bei fehlgeschlagenem globalen Standard und bereinigt die Auswahl (B3)", async () => {
    mockReadConfigBackupValues.mockResolvedValue(
      configValues({
        globalDefault: "GE-Weg-1",
        compatMappings: { "620": "GE-Proton9-28", "730": "GE-Proton9-27" },
      }),
    );
    mockSaveGlobalDefaultCompatTool.mockRejectedValueOnce({ code: "unknown-tool", detail: "" });

    const wrapper = mountDialog(configEntry());
    await flushPromises();

    await click('[data-testid="restore-confirm"]');
    await useConfirmStore().confirm();
    await flushPromises();

    expect(wrapper.emitted("restored")).toBeUndefined();
    expect(wrapper.emitted("refresh")).toHaveLength(1);
    const expectedErr = formatError({ code: "unknown-tool", detail: "" });
    expect(element('[data-testid="restore-error"]').textContent).toBe(
      t("restore.partialFailure", { error: expectedErr }),
    );
    // 620 wurde bereits geschrieben und fällt aus dem Diff; nur noch 1 Änderung (globalDefault).
    expect(element('[data-testid="restore-confirm"]').textContent).toContain(
      t("restore.apply", { n: 1 }),
    );
    await setChecked('[data-testid="restore-global"]', false);
    expect(element<HTMLButtonElement>('[data-testid="restore-confirm"]').disabled).toBe(true);
  });

  it("blockt localconfig-Backups fremder Accounts (C-3) ohne Writes", async () => {
    mockReadConfigBackupValues.mockResolvedValue({
      kind: "localconfig",
      accountId: "999",
      launchOptions: { "620": "-novid" },
    });

    mountDialog(
      configEntry({
        fileName: "localconfig-999-1700000000.vdf",
        kind: "localconfig",
        targetId: "999",
      }),
    );
    await flushPromises();

    expect(document.body.textContent).toContain(t("restore.accountMismatch", { id: "999" }));
    expect(element<HTMLButtonElement>('[data-testid="restore-confirm"]').disabled).toBe(true);
    expect(mockSaveLaunchOptionsBulk).not.toHaveBeenCalled();
  });

  it("spielt Startoptionen des passenden Accounts über das Bulk-Write-Gate zurück", async () => {
    mockReadConfigBackupValues.mockResolvedValue({
      kind: "localconfig",
      accountId: "12345",
      launchOptions: { "620": "%command%", "730": "-novid" },
    });

    const wrapper = mountDialog(
      configEntry({
        fileName: "localconfig-12345-1700000000.vdf",
        kind: "localconfig",
        targetId: "12345",
      }),
    );
    await flushPromises();

    await click('[data-testid="restore-confirm"]');

    expect(mockSaveLaunchOptionsBulk).toHaveBeenCalledWith("/home/u/.steam", "12345", [
      { appId: 620, launchOptions: "%command%" },
      { appId: 730, launchOptions: "-novid" },
    ]);
    expect(wrapper.emitted("restored")).toEqual([[2]]);
  });

  it("zeigt Schreibfehler im Dialog statt sie zu schlucken", async () => {
    mockReadConfigBackupValues.mockResolvedValue(
      configValues({ compatMappings: { "620": "GE-Proton9-28" } }),
    );
    mockSaveCompatToolsBulk.mockRejectedValue(new SteamRunningError());

    const wrapper = mountDialog(configEntry());
    await flushPromises();

    await click('[data-testid="restore-confirm"]');

    expect(element('[data-testid="restore-error"]').textContent).toBe(
      t("errors.codes.steamRunning"),
    );
    expect(wrapper.emitted("restored")).toBeUndefined();
  });

  it("zeigt Ladefehler des Backups und sperrt das Zurückspielen", async () => {
    mockReadConfigBackupValues.mockRejectedValue({ code: "not-found" });

    mountDialog(configEntry());
    await flushPromises();

    expect(element('[data-testid="restore-error"]').textContent).toBe(t("errors.codes.notFound"));
    expect(element<HTMLButtonElement>('[data-testid="restore-confirm"]').disabled).toBe(true);
  });

  it("zeigt Hinweise für fehlende Tools (auch bei unbekannten Apps und globalem Standard) und barrierefreie Namen", async () => {
    mockReadConfigBackupValues.mockResolvedValue(
      configValues({
        globalDefault: "GE-Weg-Global",
        compatMappings: { "620": "GE-Weg-1", "730": "GE-Proton9-27", "892": "GE-Weg-Unbekannt" },
      }),
    );

    mountDialog(configEntry());
    await flushPromises();

    const row892 = element('[data-testid="restore-check-892"]').closest("tr");
    expect(row892?.textContent).toContain(t("restore.unknownAppHint"));
    expect(row892?.textContent).toContain(t("restore.toolMissingHint"));
    expect(element('[data-testid="restore-global-row"]').textContent).toContain(
      t("restore.toolMissingHint"),
    );
    expect(element('[data-testid="restore-check-620"]').getAttribute("aria-label")).toBe(
      t("restore.selectRow", { name: "Portal 2" }),
    );
  });

  it("sperrt Zurückspielen mit Meldung bei fehlendem Scan oder unklarer Config-Lage", async () => {
    const scan = useScanStore();
    scan.result = null;
    mountDialog(configEntry());
    await flushPromises();

    expect(element('[data-testid="restore-no-scan"]').textContent).toBe(t("errors.noScanResult"));
    expect(element<HTMLButtonElement>('[data-testid="restore-confirm"]').disabled).toBe(true);

    scan.result = scanResult({ compatConfigStatus: "unreadable", games: [] });
    await flushPromises();
    expect(element('[data-testid="restore-config-unavailable"]').textContent).toBe(
      t("restore.configUnavailable"),
    );
    expect(element<HTMLButtonElement>('[data-testid="restore-confirm"]').disabled).toBe(true);
  });

  it("verwirft veraltete asynchrone Ladeantworten bei Backup-Wechsel und blockiert > 500 Einträge", async () => {
    const firstLoad = deferred<ConfigBackupValues>();
    const secondLoad = deferred<ConfigBackupValues>();
    mockReadConfigBackupValues
      .mockReturnValueOnce(firstLoad.promise)
      .mockReturnValueOnce(secondLoad.promise);

    const wrapper = mountDialog(configEntry({ fileName: "config-620-1700000001.vdf" }));
    await wrapper.setProps({ backup: configEntry({ fileName: "config-620-1700000002.vdf" }) });

    secondLoad.resolve(
      configValues({ compatMappings: { "620": "GE-Neu", "730": "GE-Proton9-27" } }),
    );
    await flushPromises();
    firstLoad.resolve(
      configValues({ compatMappings: { "620": "GE-Alt", "730": "GE-Proton9-27" } }),
    );
    await flushPromises();

    expect(document.body.textContent).toContain("GE-Neu");
    expect(document.body.textContent).not.toContain("GE-Alt");

    useScanStore().result = scanResult({ games: [] });
    const huge: Record<string, string> = {};
    for (let i = 1; i <= 501; i++) huge[String(i)] = "GE-Proton9-27";
    mockReadConfigBackupValues.mockResolvedValueOnce(configValues({ compatMappings: huge }));
    await wrapper.setProps({ backup: configEntry({ fileName: "config-bulk-1700000003.vdf" }) });
    await flushPromises();

    expect(element<HTMLButtonElement>('[data-testid="restore-confirm"]').disabled).toBe(true);
    expect(document.body.textContent).toContain(t("bulk.tooManyEntries", { n: 501, max: 500 }));

    const exactCap: Record<string, string> = {};
    for (let i = 1; i <= 500; i++) exactCap[String(i)] = "GE-Proton9-27";
    mockReadConfigBackupValues.mockResolvedValueOnce(configValues({ compatMappings: exactCap }));
    await wrapper.setProps({ backup: configEntry({ fileName: "config-bulk-1700000004.vdf" }) });
    await flushPromises();
    expect(element<HTMLButtonElement>('[data-testid="restore-confirm"]').disabled).toBe(false);
  });

  it("blockiert Escape, Abbrechen und Backdrop während laufendem Zurückspielen", async () => {
    const writeGate = deferred<WriteResult>();
    mockSaveCompatToolsBulk.mockReturnValueOnce(writeGate.promise);
    mockReadConfigBackupValues.mockResolvedValue(
      configValues({ compatMappings: { "620": "GE-Proton9-28", "730": "GE-Proton9-27" } }),
    );

    const wrapper = mountDialog(configEntry());
    await flushPromises();

    await click('[data-testid="restore-confirm"]');
    expect(element<HTMLButtonElement>('[data-testid="restore-cancel"]').disabled).toBe(true);

    element('[role="dialog"]').dispatchEvent(
      new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true }),
    );
    element(".backdrop").click();
    expect(wrapper.emitted("close")).toBeUndefined();

    writeGate.resolve("written");
    await flushPromises();
    expect(wrapper.emitted("restored")).toEqual([[1]]);
  });

  it("zeigt eine Leermeldung ohne Unterschiede und sperrt das Zurückspielen", async () => {
    mockReadConfigBackupValues.mockResolvedValue(
      configValues({ compatMappings: { "620": "GE-Proton9-27", "730": "GE-Proton9-27" } }),
    );

    mountDialog(configEntry());
    await flushPromises();

    expect(document.body.textContent).toContain(t("restore.empty"));
    expect(element<HTMLButtonElement>('[data-testid="restore-confirm"]').disabled).toBe(true);
  });

  it("schließen meldet close zurück", async () => {
    mockReadConfigBackupValues.mockResolvedValue(
      configValues({ compatMappings: { "620": "GE-Proton9-28" } }),
    );
    const wrapper = mountDialog(configEntry());
    await flushPromises();

    await click('[data-testid="restore-cancel"]');

    expect(wrapper.emitted("close")).toHaveLength(1);
  });

  it("zählt offene Modals, solange der Dialog offen ist", async () => {
    const ui = useUiStore();
    mockReadConfigBackupValues.mockResolvedValue(
      configValues({ compatMappings: { "620": "GE-Proton9-28" } }),
    );
    const wrapper = mountDialog(configEntry());
    await flushPromises();
    expect(ui.modalCount).toBe(1);
    wrapper.unmount();
    expect(ui.modalCount).toBe(0);
  });

  it("übersetzt einen Ladefehler bei sprachwechsel (de -> en)", async () => {
    mockReadConfigBackupValues.mockRejectedValue({ code: "not-found" });

    mountDialog(configEntry());
    await flushPromises();

    const german = element('[data-testid="restore-error"]').textContent;
    expect(german).toBe(t("errors.codes.notFound"));

    setLocale("en");
    await flushPromises();
    const english = element('[data-testid="restore-error"]').textContent;
    expect(english).toBe("Not found.");
    expect(english).not.toBe(german);
  });

  it("übersetzt einen direkten Schreibfehler bei sprachwechsel (de -> en)", async () => {
    mockReadConfigBackupValues.mockResolvedValue(
      configValues({ compatMappings: { "620": "GE-Proton9-28" } }),
    );
    mockSaveCompatToolsBulk.mockRejectedValue(new SteamRunningError());

    mountDialog(configEntry());
    await flushPromises();
    await click('[data-testid="restore-confirm"]');

    const german = element('[data-testid="restore-error"]').textContent;
    expect(german).toBe(t("errors.codes.steamRunning"));

    setLocale("en");
    await flushPromises();
    const english = element('[data-testid="restore-error"]').textContent;
    expect(english).toBe("Steam is currently running. Please close Steam before making changes.");
    expect(english).not.toBe(german);
  });

  it("übersetzt einen Teilfehler bei sprachwechsel (de -> en)", async () => {
    mockReadConfigBackupValues.mockResolvedValue(
      configValues({
        globalDefault: "GE-Weg-1",
        compatMappings: { "620": "GE-Proton9-28", "730": "GE-Proton9-27" },
      }),
    );
    mockSaveGlobalDefaultCompatTool.mockRejectedValueOnce({ code: "unknown-tool", detail: "" });

    mountDialog(configEntry());
    await flushPromises();
    await click('[data-testid="restore-confirm"]');
    await useConfirmStore().confirm();
    await flushPromises();

    const german = element('[data-testid="restore-error"]').textContent;
    expect(german).toBe(
      t("restore.partialFailure", { error: formatError({ code: "unknown-tool", detail: "" }) }),
    );

    setLocale("en");
    await flushPromises();
    const english = element('[data-testid="restore-error"]').textContent;
    expect(english).toContain("Game assignments were restored, but the global default failed:");
    expect(english).toContain("The compatibility tool is not installed or not authorized.");
    expect(english).not.toBe(german);
  });
});
