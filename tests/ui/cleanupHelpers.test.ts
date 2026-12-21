import { afterEach, describe, expect, it } from "vitest";
import type { DirectorySize } from "../../src/core/ports";
import { setLocale, t } from "../../src/ui/i18n";
import {
  attachSizes,
  combineErrors,
  confirmTitle,
  formatTrashErrors,
  toggleInSet,
} from "../../src/ui/stores/cleanupHelpers";

afterEach(() => setLocale("en"));

describe("attachSizes", () => {
  it("übernimmt gemessene größen und lässt fehlende/failed leer", () => {
    const entries: { path: string; sizeBytes?: number }[] = [
      { path: "/measured" },
      { path: "/missing" },
      { path: "/failed" },
    ];
    const sizes: Record<string, DirectorySize> = {
      "/measured": { status: "measured", sizeBytes: 8192 },
      "/missing": { status: "missing" },
      "/failed": { status: "failed", detail: "EIO" },
    };

    attachSizes(entries, sizes);

    expect(entries.map((entry) => entry.sizeBytes)).toEqual([8192, undefined, undefined]);
  });

  it("wirft bei fehlendem batch-map-eintrag (kein stilles 0)", () => {
    expect(() => attachSizes([{ path: "/x" }], {})).toThrow(/ergebnis für pfad fehlt/);
  });

  it("wirft bei unsicherer oder negativer größe", () => {
    expect(() =>
      attachSizes([{ path: "/x" }], { "/x": { status: "measured", sizeBytes: -1 } }),
    ).toThrow(/ungültige größe für pfad/);
    expect(() =>
      attachSizes([{ path: "/x" }], {
        "/x": { status: "measured", sizeBytes: Number.MAX_SAFE_INTEGER + 1 },
      }),
    ).toThrow(/ungültige größe für pfad/);
  });
});

describe("formatTrashErrors / combineErrors", () => {
  it("bündelt vorbereitungs- und execute-fehler getrennt und übersetzt", () => {
    setLocale("de");
    expect(formatTrashErrors([], [])).toBeNull();
    expect(formatTrashErrors(["a"], [])).toBe(
      t("cleanup.trashPrepareError", { n: 1, errors: "a" }),
    );
    expect(formatTrashErrors([], ["b"])).toBe(
      t("cleanup.trashExecuteError", { n: 1, errors: "b" }),
    );
    expect(formatTrashErrors(["a", "c"], ["b"])).toBe(
      `${t("cleanup.trashPrepareError", { n: 2, errors: "a; c" })}; ${t(
        "cleanup.trashExecuteError",
        { n: 1, errors: "b" },
      )}`,
    );
  });

  it("combineErrors verwirft leere teile", () => {
    expect(combineErrors([])).toBeNull();
    expect(combineErrors([null, null])).toBeNull();
    expect(combineErrors([null, "a", null, "b"])).toBe("a; b");
  });
});

describe("toggleInSet", () => {
  it("schaltet einen schlüssel an und wieder ab", () => {
    const set = new Set<string>();
    toggleInSet(set, "a");
    expect(set.has("a")).toBe(true);
    toggleInSet(set, "a");
    expect(set.has("a")).toBe(false);
  });
});

describe("confirmTitle (I-6)", () => {
  it("nutzt bei n === 1 den singular-schlüssel in de und en", () => {
    setLocale("de");
    expect(confirmTitle("cleanup.deleteConfirmSingle", "cleanup.deleteConfirmTitle", 1)).toBe(
      t("cleanup.deleteConfirmSingle", { n: 1 }),
    );
    expect(confirmTitle("cleanup.deleteConfirmSingle", "cleanup.deleteConfirmTitle", 2)).toBe(
      t("cleanup.deleteConfirmTitle", { n: 2 }),
    );

    setLocale("en");
    expect(confirmTitle("cleanup.deleteConfirmSingle", "cleanup.deleteConfirmTitle", 1)).toBe(
      t("cleanup.deleteConfirmSingle", { n: 1 }),
    );
    expect(confirmTitle("cleanup.deleteConfirmSingle", "cleanup.deleteConfirmTitle", 3)).toBe(
      t("cleanup.deleteConfirmTitle", { n: 3 }),
    );
  });
});
