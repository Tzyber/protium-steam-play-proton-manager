// @vitest-environment happy-dom
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { flushPromises, mount } from "@vue/test-utils";
import { createPinia, setActivePinia } from "pinia";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { defineComponent } from "vue";
import { setLocale, t } from "../../src/ui/i18n";
import { useScanStore } from "../../src/ui/stores/scanStore";
import { useUiStore } from "../../src/ui/stores/uiStore";
import HistoryView from "../../src/ui/views/HistoryView.vue";

const listConfigBackups = vi.fn();
const openBackupsFolder = vi.fn();
const openLogsFolder = vi.fn();
const readLogTail = vi.fn();

vi.mock("../../src/core/adapters/tauri", () => ({
  tauriPorts: {
    system: {
      listConfigBackups: (...args: unknown[]) => listConfigBackups(...args),
      openBackupsFolder: (...args: unknown[]) => openBackupsFolder(...args),
      openLogsFolder: (...args: unknown[]) => openLogsFolder(...args),
      readLogTail: (...args: unknown[]) => readLogTail(...args),
    },
  },
}));

describe("HistoryView", () => {
  beforeEach(() => {
    setLocale("de");
    setActivePinia(createPinia());
    listConfigBackups.mockReset();
    readLogTail.mockReset();
    openLogsFolder.mockReset();
  });

  it("zeigt frühere Stände mit Art, Zeitpunkt und Größe, ohne Dateinamen", async () => {
    listConfigBackups.mockResolvedValue([
      {
        fileName: "localconfig-113451388-1789062744050.vdf",
        kind: "localconfig",
        targetId: "113451388",
        timestampMs: 1789062744050,
        sizeBytes: 174080,
      },
    ]);
    readLogTail.mockResolvedValue("");

    const wrapper = mount(HistoryView);
    await vi.waitFor(() => expect(listConfigBackups).toHaveBeenCalled());
    await vi.waitFor(() => expect(wrapper.text()).toContain("Startoptionen, Account 113451388"));

    expect(wrapper.find(".title .label").text()).toBe(t("history.label"));
    expect(wrapper.find(".title h1").text()).toBe(t("history.title"));
    expect(wrapper.text()).toContain(t("history.snapshotsTitle"));
    expect(wrapper.text()).not.toContain(".vdf");
  });

  it("zeigt den Schluss des Protokolls", async () => {
    listConfigBackups.mockResolvedValue([]);
    readLogTail.mockResolvedValue("[1] [ERROR] UI-Fehler: kaputt\n");

    const wrapper = mount(HistoryView);
    await vi.waitFor(() => expect(readLogTail).toHaveBeenCalled());
    await vi.waitFor(() => expect(wrapper.find(".log").text()).toContain("UI-Fehler: kaputt"));
  });

  it("meldet einen unlesbaren Stand als Zustand statt als leere Liste", async () => {
    listConfigBackups.mockRejectedValue("unreadable");
    readLogTail.mockResolvedValue("");

    const wrapper = mount(HistoryView);
    await vi.waitFor(() => expect(listConfigBackups).toHaveBeenCalled());
    await vi.waitFor(() => expect(wrapper.text()).toContain("unlesbar"));

    expect(wrapper.text()).not.toContain(t("history.snapshotsEmpty"));
  });

  it("öffnet den Snapshots-Ordner", async () => {
    listConfigBackups.mockResolvedValue([]);
    readLogTail.mockResolvedValue("");
    openBackupsFolder.mockResolvedValue(undefined);

    const wrapper = mount(HistoryView);
    await vi.waitFor(() => expect(wrapper.find(".snapshots").exists()).toBe(true));
    await wrapper.get(".snapshots button").trigger("click");

    await vi.waitFor(() => expect(openBackupsFolder).toHaveBeenCalledTimes(1));
  });

  it("meldet einen Fehler beim Öffnen des Ordners auch bei gefülltem Protokoll", async () => {
    listConfigBackups.mockResolvedValue([]);
    readLogTail.mockResolvedValue("[1] [INFO] Start\n");
    openLogsFolder.mockRejectedValue("handler-unavailable");

    const wrapper = mount(HistoryView);
    await vi.waitFor(() => expect(wrapper.find(".log").exists()).toBe(true));
    await wrapper.get(".log-block button").trigger("click");

    await vi.waitFor(() => expect(useUiStore().notification).not.toBeNull());
  });

  it("zeigt ScanChangesPanel mit erkannten Änderungen und bewahrt die Scroll-Regeln für .entries und .log", async () => {
    listConfigBackups.mockResolvedValue([]);
    readLogTail.mockResolvedValue("");
    const scan = useScanStore();
    scan.scanDiff = {
      state: "compared",
      comparedAt: 1_700_000_000_000,
      changes: [
        {
          kind: "compat-tool",
          appId: 620,
          gameName: "Portal 2",
          before: "proton_9",
          after: "proton_10",
        },
      ],
    };

    const wrapper = mount(HistoryView);
    await vi.waitFor(() => expect(listConfigBackups).toHaveBeenCalled());

    const panel = wrapper.get('[data-testid="scan-changes-panel"]');
    expect(panel.text()).toContain("Geändert seit letztem Scan, Ursache unbekannt");
    expect(panel.text()).toContain("Portal 2");
    expect(panel.text()).toContain("proton_10");

    const source = readFileSync(
      resolve(import.meta.dirname, "../../src/ui/views/HistoryView.vue"),
      "utf8",
    );
    expect(source).toContain("max-height: 168px;");
    expect(source).toContain("overflow-y: auto;");
    expect(source).toContain("overscroll-behavior: contain;");
    expect(source).toMatch(/\.log\s*\{[\s\S]*overflow:\s*auto;/);
  });

  it.each([
    ["de", "Compat-Tools (Massenänderung)", "Startoptionen (Massenänderung), Account 113451388"],
    ["en", "compat tools (bulk)", "launch options (bulk), account 113451388"],
  ] as const)(
    "zeigt Bulk-Backups in %s lokalisiert ohne Dateinamen an",
    async (locale, expectedCompat, expectedLaunch) => {
      setLocale(locale);
      listConfigBackups.mockResolvedValue([
        {
          fileName: "config-bulk-1789062744050.vdf",
          kind: "config",
          targetId: "bulk",
          timestampMs: 1789062744050,
          sizeBytes: 8192,
        },
        {
          fileName: "localconfig-113451388-bulk-1789062744099.vdf",
          kind: "localconfig",
          targetId: "113451388-bulk",
          timestampMs: 1789062744099,
          sizeBytes: 16384,
        },
      ]);
      readLogTail.mockResolvedValue("");

      const wrapper = mount(HistoryView);
      await vi.waitFor(() => expect(wrapper.findAll(".entries li")).toHaveLength(2));

      const labels = wrapper.findAll(".entries .entry-main").map((el) => el.text());
      expect(labels).toEqual([expectedCompat, expectedLaunch]);
      expect(wrapper.text()).not.toContain(".vdf");
    },
  );

  it("zeigt den globalen Proton-Standard lokalisiert an", async () => {
    listConfigBackups.mockResolvedValue([
      {
        fileName: "config-default-1789062744050.vdf",
        kind: "config",
        targetId: "default",
        timestampMs: 1789062744050,
        sizeBytes: 4096,
      },
    ]);
    readLogTail.mockResolvedValue("");

    const wrapper = mount(HistoryView);
    await vi.waitFor(() => expect(wrapper.findAll(".entries li")).toHaveLength(1));

    expect(wrapper.find(".entries .entry-main").text()).toBe(
      t("history.snapshotCompatToolDefault"),
    );
    expect(wrapper.text()).not.toContain(".vdf");
  });

  const restoreDialogStub = defineComponent({
    name: "RestoreDialogStub",
    props: { backup: { type: Object, required: true } },
    emits: ["close", "restored", "refresh"],
    template: `<div data-testid="restore-stub">{{ backup.fileName }}</div>`,
  });

  function mountWithDialogStub() {
    return mount(HistoryView, {
      global: { stubs: { BackupRestoreDialog: restoreDialogStub } },
    });
  }

  it("öffnet je Stand einen Wiederherstellungsdialog mit dem Backup", async () => {
    listConfigBackups.mockResolvedValue([
      {
        fileName: "config-620-1789062744050.vdf",
        kind: "config",
        targetId: "620",
        timestampMs: 1789062744050,
        sizeBytes: 4096,
      },
    ]);
    readLogTail.mockResolvedValue("");

    const wrapper = mountWithDialogStub();
    await vi.waitFor(() => expect(wrapper.findAll(".entries li")).toHaveLength(1));

    const button = wrapper.get('[data-testid="restore-open-config-620-1789062744050.vdf"]');
    expect(button.text()).toBe(t("history.restoreAction"));
    expect(button.attributes("aria-label")).toBe(
      t("history.restoreEntryLabel", {
        label: t("history.snapshotCompatTool", { id: "620" }),
      }),
    );
    expect(wrapper.find('[data-testid="restore-stub"]').exists()).toBe(false);

    await button.trigger("click");

    const dialog = wrapper.findComponent(restoreDialogStub);
    expect(dialog.props("backup").fileName).toBe("config-620-1789062744050.vdf");

    dialog.vm.$emit("refresh");
    await flushPromises();
    expect(listConfigBackups).toHaveBeenCalledTimes(2);

    dialog.vm.$emit("close");
    await flushPromises();
    expect(wrapper.find('[data-testid="restore-stub"]').exists()).toBe(false);
  });

  it("lädt die Stände nach dem Zurückspielen neu und meldet die Anzahl", async () => {
    listConfigBackups.mockResolvedValue([
      {
        fileName: "config-620-1789062744050.vdf",
        kind: "config",
        targetId: "620",
        timestampMs: 1789062744050,
        sizeBytes: 4096,
      },
    ]);
    readLogTail.mockResolvedValue("");

    const wrapper = mountWithDialogStub();
    await vi.waitFor(() => expect(wrapper.findAll(".entries li")).toHaveLength(1));
    await wrapper.get('[data-testid="restore-open-config-620-1789062744050.vdf"]').trigger("click");
    const dialog = wrapper.findComponent(restoreDialogStub);

    dialog.vm.$emit("restored", 2);
    await flushPromises();

    expect(useUiStore().notification?.message).toBe(t("restore.restored", { n: 2 }));
    expect(useUiStore().notification?.kind).toBe("success");
    expect(listConfigBackups).toHaveBeenCalledTimes(2);
    expect(wrapper.find('[data-testid="restore-stub"]').exists()).toBe(false);
  });
});
