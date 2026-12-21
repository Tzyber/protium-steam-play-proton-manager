// @vitest-environment happy-dom

import { mount } from "@vue/test-utils";
import { afterEach, describe, expect, it, vi } from "vitest";
import GameDetailHeader from "../../src/ui/components/GameDetailHeader.vue";
import { setLocale } from "../../src/ui/i18n";
import { game as makeGame } from "../support/factories";

vi.mock("../../src/ui/stores/uiStore", async () => {
  const { createUiStoreStub } = await import("../support/uiStoreStub");
  return { useUiStore: () => createUiStoreStub() };
});

vi.mock("../../src/core/adapters/tauri", async () => {
  const { fakePorts } = await import("../support/fakePorts");
  return { tauriPorts: fakePorts() };
});

function mountHeader(protonDb: ReturnType<typeof makeGame>["protonDb"], protonDbLoading = false) {
  return mount(GameDetailHeader, {
    props: {
      game: makeGame({ appId: 620, name: "Portal 2", protonDb }),
      titleId: "drawer-title",
      cover: null,
      protonDbLoading,
    },
  });
}

afterEach(() => {
  document.body.innerHTML = "";
  setLocale("en");
});

describe("GameDetailHeader ProtonDB-Berichtszahl und Trend", () => {
  it("zeigt Berichtszahl (Plural/Singular) und abweichenden Trend ohne doppeltes Tier im DOM auf DE und EN", () => {
    setLocale("de");
    const dePlural = mountHeader({
      tier: "gold",
      confidence: "strong",
      total: 1240,
      trendingTier: "platinum",
    });
    expect(dePlural.get(".tier").text()).toContain("Gold");
    const deText = dePlural.get(".meta-tier").text();
    expect(deText).not.toContain("Gold");
    expect(deText).toContain("1.240 Berichte");
    expect(deText).toContain("Trend: Platin");
    expect(dePlural.get('[data-testid="protondb-total"]').attributes("title")).toBeUndefined();
    expect(dePlural.get('[data-testid="protondb-trend"]').attributes("title")).toBeUndefined();

    const deSingle = mountHeader({
      tier: "silver",
      confidence: "good",
      total: 1,
    });
    expect(deSingle.get(".meta-tier").text()).toContain("1 Bericht");
    expect(deSingle.find('[data-testid="protondb-trend"]').exists()).toBe(false);

    setLocale("en");
    const enPlural = mountHeader({
      tier: "gold",
      confidence: "strong",
      total: 1240,
      trendingTier: "platinum",
    });
    expect(enPlural.get(".tier").text()).toContain("Gold");
    const enText = enPlural.get(".meta-tier").text();
    expect(enText).not.toContain("Gold");
    expect(enText).toContain("1,240 reports");
    expect(enText).toContain("trend: Platinum");

    const enSingle = mountHeader({
      tier: "silver",
      confidence: "good",
      total: 1,
    });
    expect(enSingle.get(".meta-tier").text()).toContain("1 report");
  });

  it("zeigt bei fehlendem total keine 0 und bei fehlendem, unbekanntem oder identischem Trend kein Trend-Label", () => {
    setLocale("de");
    const wrapper = mountHeader({
      tier: "gold",
      confidence: "strong",
      trendingTier: "unknown",
    });
    expect(wrapper.get(".tier").text()).toContain("Gold");
    const text = wrapper.get(".meta-tier").text();
    expect(text).toContain("ProtonDB");
    expect(text).not.toContain("Gold");
    expect(text).not.toContain("0");
    expect(text).not.toContain("Bericht");
    expect(text).not.toContain("Trend");
    expect(wrapper.find('[data-testid="protondb-total"]').exists()).toBe(false);
    expect(wrapper.find('[data-testid="protondb-trend"]').exists()).toBe(false);

    const sameTrend = mountHeader({
      tier: "platinum",
      confidence: "strong",
      total: 353,
      trendingTier: "platinum",
    });
    expect(sameTrend.find('[data-testid="protondb-trend"]').exists()).toBe(false);
    expect(sameTrend.get(".meta-tier").text()).toContain("353 Berichte");
    expect(sameTrend.get(".meta-tier").text()).not.toContain("Trend");
  });

  it("zeigt bei fehlendem protonDb Unknown, explizites total: 0 und blendet Details während protonDbLoading aus", () => {
    setLocale("de");
    const missing = mountHeader(null);
    expect(missing.find(".tier").exists()).toBe(false);
    expect(missing.get(".meta-tier").text()).toContain("Unbekannt");

    const zero = mountHeader({ tier: "unknown", confidence: "unknown", total: 0 });
    expect(zero.get('[data-testid="protondb-total"]').text()).toContain("0 Berichte");

    const loading = mountHeader(
      { tier: "gold", confidence: "strong", total: 42, trendingTier: "platinum" },
      true,
    );
    expect(loading.get(".meta-tier").text()).toContain("ProtonDB lädt…");
    expect(loading.find('[data-testid="protondb-total"]').exists()).toBe(false);
    expect(loading.find('[data-testid="protondb-trend"]').exists()).toBe(false);
  });

  it("rendert keinen Support-Copy-Button mehr im Header", () => {
    const wrapper = mountHeader({ tier: "gold", confidence: "strong" });
    expect(wrapper.find('[data-testid="support-copy"]').exists()).toBe(false);
  });
});
