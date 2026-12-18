// @vitest-environment happy-dom

import { mount } from "@vue/test-utils";
import { createPinia, setActivePinia } from "pinia";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import OrphanPanel from "../../src/ui/components/OrphanPanel.vue";
import { useSelection } from "../../src/ui/composables/useSelection";
import { shortDate } from "../../src/ui/dateTime";
import { setLocale, t } from "../../src/ui/i18n";
import { useCleanupStore } from "../../src/ui/stores/cleanupStore";
import { orphan as makeOrphan } from "../support/factories";

describe("OrphanPanel Spielstands-Hinweis (F9)", () => {
  beforeEach(() => {
    setActivePinia(createPinia());
    setLocale("de");
  });

  afterEach(() => {
    document.body.innerHTML = "";
    setLocale("en");
  });

  it("rendert found (mit und ohne Datum), empty und unknown sichtbar ohne Hover-only", () => {
    const store = useCleanupStore();
    const oFound = makeOrphan(101, "compatdata", 4096);
    const oFoundNoDate = makeOrphan(102, "compatdata", 4096);
    const oEmpty = makeOrphan(103, "compatdata", 4096);
    const oUnknown = makeOrphan(104, "compatdata", 4096);
    const ts = 1_750_000_000;
    store.orphanSaveHints = {
      [oFound.path]: {
        appId: 101,
        library: oFound.library,
        state: "found",
        fileCount: 4,
        latestModifiedSecs: ts,
      },
      [oFoundNoDate.path]: {
        appId: 102,
        library: oFoundNoDate.library,
        state: "found",
        fileCount: 1,
      },
      [oEmpty.path]: {
        appId: 103,
        library: oEmpty.library,
        state: "empty",
        fileCount: 0,
      },
      [oUnknown.path]: {
        appId: 104,
        library: oUnknown.library,
        state: "unknown",
        fileCount: 0,
      },
    };
    const entries = [oFound, oFoundNoDate, oEmpty, oUnknown];
    const selection = useSelection(() => entries);

    const wrapper = mount(OrphanPanel, {
      props: { kind: "prefix", entries, selection },
      attachTo: document.body,
    });
    const hints = wrapper.findAll('[data-testid="orphan-save-hint"]');
    expect(hints).toHaveLength(4);
    expect(hints[0]?.text()).toContain("enthält vermutlich Spielstände");
    expect(hints[0]?.text()).toContain("4 Dateien");
    expect(hints[0]?.text()).toContain(shortDate(ts * 1000));
    expect(hints[0]?.classes()).toContain("rsave--found");

    expect(hints[1]?.text()).toContain("enthält vermutlich Spielstände");
    expect(hints[1]?.text()).toContain("1 Datei");

    expect(hints[2]?.text()).toContain("keine Dateien in den geprüften Spielstandordnern");
    expect(hints[2]?.classes()).toContain("rsave--empty");

    expect(hints[3]?.text()).toContain("Spielstände unbekannt");
    expect(hints[3]?.classes()).toContain("rsave--unknown");
    wrapper.unmount();
  });

  it("rendert fehlenden Hint-Eintrag als unknown und niemals als empty (Q3)", () => {
    const entry = makeOrphan(201, "compatdata", 1024);
    const selection = useSelection(() => [entry]);

    const wrapper = mount(OrphanPanel, {
      props: { kind: "prefix", entries: [entry], selection },
    });
    const hint = wrapper.get('[data-testid="orphan-save-hint"]');
    expect(hint.text()).toContain("Spielstände unbekannt");
    expect(hint.text()).not.toContain("keine Dateien");
    expect(hint.classes()).toContain("rsave--unknown");
    wrapper.unmount();
  });

  it("zeigt keinen Spielstands-Hinweis auf Shader-Cache-Orphans", () => {
    const entry = makeOrphan(301, "shadercache", 1024);
    const selection = useSelection(() => [entry]);

    const wrapper = mount(OrphanPanel, {
      props: { kind: "shader", entries: [entry], selection },
    });
    expect(wrapper.find('[data-testid="orphan-save-hint"]').exists()).toBe(false);
    wrapper.unmount();
  });

  it.each(["de", "en"] as const)(
    "bindet ExplainInfo mit Topic orphan-save-hint bei Prefix-Orphans (%s)",
    async (locale) => {
      setLocale(locale);
      const entry = makeOrphan(401, "compatdata", 1024);
      const selection = useSelection(() => [entry]);

      const wrapper = mount(OrphanPanel, {
        props: { kind: "prefix", entries: [entry], selection },
        attachTo: document.body,
      });
      const trigger = wrapper.get('[data-testid="explain-trigger"]');
      expect(trigger.attributes("aria-label")).toBe(
        t("explain.open", { topic: t("explain.topics.orphanSaveHint.title") }),
      );
      await trigger.trigger("click");
      const dialog = document.body.querySelector('[role="dialog"]');
      expect(dialog?.textContent).toContain(t("explain.topics.orphanSaveHint.meaning"));
      wrapper.unmount();
    },
  );
});
