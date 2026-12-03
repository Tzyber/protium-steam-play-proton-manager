import { createPinia, setActivePinia } from "pinia";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { useLibraryStore } from "../../src/ui/stores/libraryStore";
import { useUiStore } from "../../src/ui/stores/uiStore";

describe("uiStore notification", () => {
  beforeEach(() => {
    setActivePinia(createPinia());
    vi.useFakeTimers();
  });

  afterEach(() => {
    vi.useRealTimers();
  });

  it("showNotification setzt notification", () => {
    const ui = useUiStore();
    expect(ui.notification).toBeNull();
    ui.showNotification("kaputt");
    expect(ui.notification?.message).toBe("kaputt");
  });

  it("neue notification überschreibt alte + resettet timer", () => {
    const ui = useUiStore();
    ui.showNotification("erster fehler");
    vi.advanceTimersByTime(10_000);
    ui.showNotification("zweiter fehler");
    expect(ui.notification?.message).toBe("zweiter fehler");

    // ohne clearTimeout hätte der timer des ersten calls bei t=30s gefeuert
    // (20s nach dem zweiten call) und die zweite notification gekillt.
    vi.advanceTimersByTime(19_000); // t=29s, timer1 wäre noch nicht gefeuert
    expect(ui.notification?.message).toBe("zweiter fehler");
    vi.advanceTimersByTime(10_000); // t=39s, timer1 hätte längst gefeuert
    expect(ui.notification?.message).toBe("zweiter fehler");
    vi.advanceTimersByTime(1_000); // t=40s, timer2 feuert
    expect(ui.notification).toBeNull();
  });

  it("auto-dismiss nach 30s", () => {
    const ui = useUiStore();
    ui.showNotification("kaputt");
    vi.advanceTimersByTime(29_999);
    expect(ui.notification).not.toBeNull();
    vi.advanceTimersByTime(1);
    expect(ui.notification).toBeNull();
  });

  it("dismissNotification räumt sofort auf + hinterlässt keinen timer", () => {
    const ui = useUiStore();
    ui.showNotification("kaputt");
    ui.dismissNotification();
    expect(ui.notification).toBeNull();
    expect(vi.getTimerCount()).toBe(0);
    vi.advanceTimersByTime(60_000);
    expect(ui.notification).toBeNull();
  });

  it("dismiss ohne notification ist ein no-op", () => {
    const ui = useUiStore();
    expect(() => ui.dismissNotification()).not.toThrow();
  });
});

describe("uiStore modal-zähler (V2)", () => {
  beforeEach(() => setActivePinia(createPinia()));

  it("zählt offene erklär-dialoge und läuft nicht ins negative", () => {
    const ui = useUiStore();
    expect(ui.explanationCount).toBe(0);

    ui.openExplanation();
    ui.openExplanation();
    expect(ui.explanationCount).toBe(2);

    ui.closeExplanation();
    expect(ui.explanationCount).toBe(1);
    ui.closeExplanation();
    ui.closeExplanation();
    expect(ui.explanationCount).toBe(0);
  });

  it("zählt generische modaldialoge getrennt von erklär-dialogen", () => {
    const ui = useUiStore();

    ui.openModal();
    expect(ui.modalCount).toBe(1);
    expect(ui.explanationCount).toBe(0);

    ui.closeModal();
    ui.closeModal();
    expect(ui.modalCount).toBe(0);
  });
});

describe("uiStore ansichtswechsel und auswahl (Review V2)", () => {
  beforeEach(() => setActivePinia(createPinia()));

  it("gibt die auswahl beim verlassen der library frei", () => {
    const ui = useUiStore();
    ui.openGame(620);
    expect(ui.selectedAppId).toBe(620);

    ui.go("cleanup");
    expect(ui.selectedAppId).toBeNull();
    expect(ui.activeView).toBe("cleanup");

    // innerhalb der library bleibt sie stehen (der drawer wechselt nur die daten)
    ui.openGame(620);
    ui.go("library");
    expect(ui.selectedAppId).toBe(620);
  });

  it("springt aus dem proton-manager in die library mit dem tool-filter", () => {
    const ui = useUiStore();
    const library = useLibraryStore();
    library.compatTools = ["anderes-tool"];

    ui.showLibraryForTool("GE-Proton9-27");

    expect(ui.activeView).toBe("library");
    expect(library.compatTools).toEqual(["GE-Proton9-27"]);
  });
});

describe("uiStore proton-sektionen", () => {
  beforeEach(() => setActivePinia(createPinia()));

  it("startet mit allen drei Sektionen offen und behält Änderungen über View-Wechsel bei", () => {
    const ui = useUiStore();
    expect(ui.protonSections).toEqual({
      installed: true,
      builtin: true,
      releases: true,
    });

    ui.setProtonSection("builtin", false);
    expect(ui.protonSections).toEqual({
      installed: true,
      builtin: false,
      releases: true,
    });

    ui.go("library");
    ui.go("proton");
    expect(ui.protonSections).toEqual({
      installed: true,
      builtin: false,
      releases: true,
    });
  });
});
