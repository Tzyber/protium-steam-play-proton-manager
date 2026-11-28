import { createPinia, setActivePinia } from "pinia";
import { beforeEach, describe, expect, it } from "vitest";
import { useLibraryStore } from "../../src/ui/stores/libraryStore";

describe("libraryStore", () => {
  beforeEach(() => {
    setActivePinia(createPinia());
  });

  it("setSort mit neuem key setzt key + default-richtung des keys", () => {
    const lib = useLibraryStore();
    lib.setSort("size");
    expect(lib.sortKey).toBe("size");
    expect(lib.sortDir).toBe("desc"); // größe default: absteigend

    lib.setSort("name");
    expect(lib.sortKey).toBe("name");
    expect(lib.sortDir).toBe("asc"); // name default: aufsteigend

    lib.setSort("tier");
    expect(lib.sortKey).toBe("tier");
    expect(lib.sortDir).toBe("desc");

    lib.setSort("lastPlayed");
    expect(lib.sortKey).toBe("lastPlayed");
    expect(lib.sortDir).toBe("desc"); // zuletzt gespielt default: absteigend
  });

  it("setSort mit demselben key toggelt die richtung", () => {
    const lib = useLibraryStore();
    expect(lib.sortKey).toBe("name");
    expect(lib.sortDir).toBe("asc");

    lib.setSort("name");
    expect(lib.sortDir).toBe("desc");
    lib.setSort("name");
    expect(lib.sortDir).toBe("asc");
  });

  it("toggle fügt hinzu wenn abwesend, entfernt wenn vorhanden", () => {
    const lib = useLibraryStore();
    lib.toggle("tiers", "gold");
    lib.toggle("tiers", "bronze");
    lib.toggle("compatTools", "GE-Proton10-1");
    lib.toggle("libraries", "/mnt/lib");

    expect(lib.tiers).toEqual(["gold", "bronze"]);
    expect(lib.compatTools).toEqual(["GE-Proton10-1"]);
    expect(lib.libraries).toEqual(["/mnt/lib"]);

    lib.toggle("tiers", "gold");
    expect(lib.tiers).toEqual(["bronze"]);
  });

  it("activeFilterCount zählt alle drei filter-arten", () => {
    const lib = useLibraryStore();
    expect(lib.activeFilterCount).toBe(0);

    lib.toggle("tiers", "gold");
    lib.toggle("compatTools", "proton-experimental");
    lib.toggle("libraries", "/home");
    lib.toggle("libraries", "/mnt");
    expect(lib.activeFilterCount).toBe(4);
  });

  it("proton-check ist ein resetbarer filter und zählt als aktiv", () => {
    const lib = useLibraryStore();
    expect(lib.protonCheck).toBe(false);
    expect(lib.activeFilterCount).toBe(0);

    lib.protonCheck = true;

    expect(lib.protonCheck).toBe(true);
    expect(lib.activeFilterCount).toBe(1);

    lib.reset();

    expect(lib.protonCheck).toBe(false);
    expect(lib.activeFilterCount).toBe(0);
  });

  it("prefixDiffers ist ein resetbarer filter und zaehlt als aktiv", () => {
    const lib = useLibraryStore();
    expect(lib.prefixDiffers).toBe(false);
    expect(lib.activeFilterCount).toBe(0);

    lib.prefixDiffers = true;

    expect(lib.prefixDiffers).toBe(true);
    expect(lib.activeFilterCount).toBe(1);

    lib.reset();

    expect(lib.prefixDiffers).toBe(false);
    expect(lib.activeFilterCount).toBe(0);
  });

  it("cycleCompatSource zyklt null → unavailable → default → null und zählt als filter", () => {
    const lib = useLibraryStore();
    expect(lib.compatSource).toBeNull();
    expect(lib.activeFilterCount).toBe(0);

    lib.cycleCompatSource();
    expect(lib.compatSource).toBe("unavailable");
    expect(lib.activeFilterCount).toBe(1);

    lib.cycleCompatSource();
    expect(lib.compatSource).toBe("default");
    expect(lib.activeFilterCount).toBe(1);

    lib.cycleCompatSource();
    expect(lib.compatSource).toBeNull();
    expect(lib.activeFilterCount).toBe(0);
  });

  it("reset setzt die quelle der proton-zuordnung zurück", () => {
    const lib = useLibraryStore();
    lib.cycleCompatSource();
    expect(lib.compatSource).toBe("unavailable");

    lib.reset();

    expect(lib.compatSource).toBeNull();
    expect(lib.activeFilterCount).toBe(0);
  });

  it("set-getter spiegeln die arrays als Set", () => {
    const lib = useLibraryStore();
    lib.toggle("tiers", "platinum");
    expect(lib.tierSet.has("platinum")).toBe(true);
    expect(lib.compatToolSet.size).toBe(0);
    expect(lib.librarySet.size).toBe(0);
  });

  it("pruneFilters entfernt tote library- und tool-werte und erhält die reihenfolge der auswahl", () => {
    const lib = useLibraryStore();
    lib.libraries = ["/gone", "/kept", "/also-gone", "/kept-2"];
    lib.compatTools = ["old", "installed", "weg", "installed-2"];
    expect(lib.activeFilterCount).toBe(8);

    // inventar-reihenfolge weicht bewusst ab: die auswahl behält ihre eigene
    lib.pruneFilters({
      libraries: ["/kept-2", "/kept"],
      compatTools: ["installed-2", "installed"],
    });

    expect(lib.libraries).toEqual(["/kept", "/kept-2"]);
    expect(lib.compatTools).toEqual(["installed", "installed-2"]);
    expect(lib.activeFilterCount).toBe(4);
  });

  it("pruneFilters lässt tiers, compatSource, protonCheck, search und sortierung unverändert", () => {
    const lib = useLibraryStore();
    lib.search = "witcher";
    lib.setSort("tier");
    lib.toggle("tiers", "gold");
    lib.cycleCompatSource();
    lib.protonCheck = true;
    lib.libraries = ["/gone"];
    lib.compatTools = ["old"];

    lib.pruneFilters({ libraries: [], compatTools: [] });

    expect(lib.libraries).toEqual([]);
    expect(lib.compatTools).toEqual([]);
    expect(lib.tiers).toEqual(["gold"]);
    expect(lib.compatSource).toBe("unavailable");
    expect(lib.protonCheck).toBe(true);
    expect(lib.search).toBe("witcher");
    expect(lib.sortKey).toBe("tier");
    expect(lib.sortDir).toBe("desc");
  });

  it("reset leert suche + filter, lässt die sortierung unangetastet", () => {
    const lib = useLibraryStore();
    lib.search = "witcher";
    lib.setSort("size");
    lib.toggle("tiers", "gold");
    lib.toggle("compatTools", "GE-Proton10-1");
    lib.toggle("libraries", "/mnt");

    lib.reset();

    expect(lib.search).toBe("");
    expect(lib.tiers).toEqual([]);
    expect(lib.compatTools).toEqual([]);
    expect(lib.libraries).toEqual([]);
    expect(lib.activeFilterCount).toBe(0);
    // sortierung ist ansichts-präferenz, kein filter, reset rührt sie nicht an
    expect(lib.sortKey).toBe("size");
    expect(lib.sortDir).toBe("desc");
  });

  it("restoreSort schreibt nur übergebene werte und nutzt DEFAULT_DIR bei fehlender richtung", () => {
    const lib = useLibraryStore();

    lib.restoreSort(undefined, undefined);
    expect(lib.sortKey).toBe("name");
    expect(lib.sortDir).toBe("asc");

    lib.restoreSort("size");
    expect(lib.sortKey).toBe("size");
    expect(lib.sortDir).toBe("desc");

    lib.restoreSort("size", "asc");
    expect(lib.sortKey).toBe("size");
    expect(lib.sortDir).toBe("asc");

    lib.restoreSort("tier");
    expect(lib.sortKey).toBe("tier");
    expect(lib.sortDir).toBe("desc");

    lib.restoreSort("lastPlayed");
    expect(lib.sortKey).toBe("lastPlayed");
    expect(lib.sortDir).toBe("desc");

    lib.restoreSort(undefined, "asc");
    expect(lib.sortKey).toBe("lastPlayed");
    expect(lib.sortDir).toBe("asc");
  });
});
