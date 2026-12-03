// @vitest-environment happy-dom

import { mount } from "@vue/test-utils";
import { afterEach, describe, expect, it, vi } from "vitest";
import BuiltinToolsPanel from "../../src/ui/components/BuiltinToolsPanel.vue";
import { setLocale, t } from "../../src/ui/i18n";

vi.mock("../../src/ui/stores/uiStore", () => ({
  useUiStore: () => ({
    inertMain: false,
    explanationCount: 0,
    openExplanation: vi.fn(),
    closeExplanation: vi.fn(),
  }),
}));

afterEach(() => {
  document.body.innerHTML = "";
  setLocale("en");
});

describe("BuiltinToolsPanel", () => {
  it("rendert Valve-Protons und Runtimes read-only ohne Löschknopf und zeigt gemessene sowie unbekannte Größen", () => {
    setLocale("de");
    const wrapper = mount(BuiltinToolsPanel, {
      props: {
        builtinProtons: [
          {
            internalName: "proton_experimental",
            displayName: "Proton Experimental",
            appId: 1493710,
            installdir: "Proton - Experimental",
            sizeBytes: 1_048_576,
            usedBy: [620, 730],
          },
          {
            internalName: "proton_10",
            displayName: "Proton 10.0",
            appId: 3658110,
            sizeBytes: undefined,
            usedBy: [],
          },
        ],
        runtimes: [
          {
            appId: 1628350,
            displayName: "Steam Linux Runtime 3.0 (sniper)",
            internalName: "steamlinuxruntime_sniper",
            sizeBytes: 2_097_152,
            usedBy: [570],
          },
          {
            appId: 1826330,
            displayName: "Proton EasyAntiCheat Runtime",
            sizeBytes: undefined,
            usedBy: [],
          },
        ],
      },
    });

    expect(wrapper.findAll("button.rm")).toHaveLength(0);
    const rows = wrapper.findAll("li");
    expect(rows).toHaveLength(4);

    // Proton Experimental: gemessene Größe, Steam-Badge, klickbare Zuordnung
    const expRow = rows[0];
    if (!expRow) throw new Error("Proton Experimental fehlt");
    expect(expRow.text()).toContain("Proton Experimental");
    expect(expRow.text()).toContain("proton_experimental");
    expect(expRow.text()).toContain("1.0 MB");
    expect(expRow.text()).toContain("Steam");
    expect(expRow.get("button.used").text()).toContain("2");

    // Proton 10.0: fehlende Größe -> "nicht gemessen", niemals "0 B"
    const p10Row = rows[1];
    if (!p10Row) throw new Error("Proton 10.0 fehlt");
    expect(p10Row.text()).toContain("nicht gemessen");
    expect(p10Row.text()).not.toContain("0 B");
    expect(p10Row.text()).toContain("keine bekannte explizite spielzuordnung");

    // Wählbare Runtime: klickbare Zuordnung
    const sniperRow = rows[2];
    if (!sniperRow) throw new Error("Sniper Runtime fehlt");
    expect(sniperRow.text()).toContain("Steam Linux Runtime 3.0 (sniper)");
    expect(sniperRow.text()).toContain("steamlinuxruntime_sniper");
    expect(sniperRow.text()).toContain("2.0 MB");
    expect(sniperRow.get("button.used").text()).toContain("1");

    // Hilfs-Runtime ohne internalName: neutraler Hinweis statt "keine Zuordnung"
    const eacRow = rows[3];
    if (!eacRow) throw new Error("EAC Runtime fehlt");
    expect(eacRow.text()).toContain("Proton EasyAntiCheat Runtime");
    expect(eacRow.text()).toContain("nicht gemessen");
    expect(eacRow.text()).not.toContain("0 B");
    expect(eacRow.text()).toContain("Steam-Runtime");
    expect(eacRow.text()).not.toContain("keine bekannte explizite spielzuordnung");
    expect(eacRow.find("button.used").exists()).toBe(false);
  });

  it("emittiert select-tool beim Klick auf explizite Zuordnungen und bietet ExplainInfo", async () => {
    setLocale("en");
    const wrapper = mount(BuiltinToolsPanel, {
      props: {
        builtinProtons: [
          {
            internalName: "proton_experimental",
            displayName: "Proton Experimental",
            appId: 1493710,
            sizeBytes: undefined,
            usedBy: [620],
          },
        ],
        runtimes: [
          {
            appId: 1628350,
            displayName: "Steam Linux Runtime 3.0 (sniper)",
            internalName: "steamlinuxruntime_sniper",
            usedBy: [570],
          },
          {
            appId: 1826330,
            displayName: "Proton EasyAntiCheat Runtime",
            usedBy: [],
          },
        ],
      },
    });

    expect(wrapper.text()).toContain("not measured");
    expect(wrapper.text()).toContain("Steam runtime");
    expect(wrapper.find('[data-testid="explain-trigger"]').exists()).toBe(true);

    const buttons = wrapper.findAll("button.used");
    expect(buttons).toHaveLength(2);
    await buttons[0]?.trigger("click");
    await buttons[1]?.trigger("click");
    expect(wrapper.emitted("select-tool")).toEqual([
      ["proton_experimental"],
      ["steamlinuxruntime_sniper"],
    ]);
  });

  it("klappt Valve-Protons und Runtimes per Toggle-Button ein und aus ohne ExplainInfo auszulösen", async () => {
    const props = {
      builtinProtons: [
        {
          internalName: "proton_experimental",
          displayName: "Proton Experimental",
          appId: 1493710,
          sizeBytes: 1024,
          usedBy: [620],
        },
      ],
      runtimes: [],
    };

    setLocale("de");
    const wrapper = mount(BuiltinToolsPanel, { props });
    const toggle = wrapper.get('[data-testid="toggle-section-builtin"]');
    const panel = wrapper.get("#proton-builtin-panel");

    expect(toggle.attributes("aria-expanded")).toBe("true");
    expect(toggle.attributes("aria-controls")).toBe("proton-builtin-panel");
    expect(toggle.attributes("aria-label")).toBe(
      t("proton.collapseSection", { section: t("proton.steamBuiltinTitle") }),
    );
    expect(panel.attributes("style")).toBeUndefined();

    await toggle.trigger("click");
    expect(toggle.attributes("aria-expanded")).toBe("false");
    expect(toggle.attributes("aria-label")).toBe(
      t("proton.expandSection", { section: t("proton.steamBuiltinTitle") }),
    );
    expect(panel.attributes("style")).toContain("display: none");

    await wrapper.get('[data-testid="explain-trigger"]').trigger("click");
    expect(toggle.attributes("aria-expanded")).toBe("false");

    setLocale("en");
    await wrapper.vm.$nextTick();
    expect(toggle.attributes("aria-label")).toBe(
      t("proton.expandSection", { section: t("proton.steamBuiltinTitle") }),
    );

    await toggle.trigger("click");
    expect(toggle.attributes("aria-expanded")).toBe("true");
    expect(panel.attributes("style")).toBeUndefined();
  });
});
