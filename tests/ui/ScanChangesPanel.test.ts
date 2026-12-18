// @vitest-environment happy-dom

import { mount } from "@vue/test-utils";
import { afterEach, describe, expect, it, vi } from "vitest";
import ScanChangesPanel from "../../src/ui/components/ScanChangesPanel.vue";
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

describe("ScanChangesPanel", () => {
  it("zeigt erkannte Änderungen mit verpflichtendem Wording, ohne Klartext-Startoptionen und mit ExplainInfo", () => {
    setLocale("de");
    const wrapper = mount(ScanChangesPanel, {
      props: {
        diff: {
          state: "compared",
          comparedAt: 1_700_000_000_000,
          changes: [
            {
              kind: "default-compat-tool",
              before: "proton_9",
              after: "proton_10",
            },
            {
              kind: "compat-tool",
              appId: 620,
              gameName: "Portal 2",
              before: "proton_9",
              after: "GE-Proton9-27",
            },
            {
              kind: "launch-options",
              appId: 620,
              gameName: "Portal 2",
            },
          ],
        },
      },
    });

    expect(wrapper.text()).toContain("Geändert seit letztem Scan, Ursache unbekannt");
    expect(wrapper.find('[data-testid="explain-trigger"]').exists()).toBe(true);
    const items = wrapper.findAll(".changes li");
    expect(items).toHaveLength(3);
    expect(items[0]?.text()).toContain("Globaler Standard");
    expect(items[0]?.text()).toContain("proton_9");
    expect(items[0]?.text()).toContain("proton_10");
    expect(items[1]?.text()).toContain("Portal 2");
    expect(items[1]?.text()).toContain("GE-Proton9-27");
    expect(items[2]?.text()).toContain("Portal 2");
    expect(items[2]?.text()).toContain("Startoptionen");
    expect(items[2]?.text()).toContain("geändert");

    setLocale("en");
    const enWrapper = mount(ScanChangesPanel, {
      props: {
        diff: {
          state: "compared",
          comparedAt: 1_700_000_000_000,
          changes: [{ kind: "launch-options", appId: 620, gameName: "Portal 2" }],
        },
      },
    });
    expect(enWrapper.text()).toContain("Changed since last scan, cause unknown");
    expect(enWrapper.text()).toContain("launch options");
  });

  it("zeigt ehrliche neutrale Statushinweise ohne Alarmrolle bei Baseline, fehlender Config oder leerem Diff", () => {
    setLocale("de");
    for (const diff of [
      null,
      { state: "baseline" as const, comparedAt: null, changes: [] },
      { state: "environment-changed" as const, comparedAt: null, changes: [] },
      { state: "config-unavailable" as const, comparedAt: 1_000, changes: [] },
      { state: "compared" as const, comparedAt: 1_000, changes: [] },
      { state: "unavailable" as const, comparedAt: null, changes: [] },
    ]) {
      const wrapper = mount(ScanChangesPanel, { props: { diff } });
      expect(wrapper.findAll(".changes li")).toHaveLength(0);
      expect(wrapper.find('[role="alert"]').exists()).toBe(false);
      expect(wrapper.find(".empty").exists()).toBe(true);
    }
  });

  it("nutzt t('library.unknownApp') für fehlenden Spielnamen bei compat-tool und launch-options", () => {
    for (const loc of ["de", "en"] as const) {
      setLocale(loc);
      const wrapper = mount(ScanChangesPanel, {
        props: {
          diff: {
            state: "compared",
            comparedAt: 1_700_000_000_000,
            changes: [
              {
                kind: "compat-tool",
                appId: 440,
                gameName: "",
                before: "proton_9",
                after: "proton_10",
              },
              {
                kind: "launch-options",
                appId: 440,
                gameName: "",
              },
            ],
          },
        },
      });
      const expectedLabel = t("library.unknownApp", { appId: 440 });
      const items = wrapper.findAll(".changes li");
      expect(items).toHaveLength(2);
      expect(items[0]?.text()).toContain(expectedLabel);
      expect(items[1]?.text()).toContain(expectedLabel);
    }
  });
});
