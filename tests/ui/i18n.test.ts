// @vitest-environment happy-dom

import { afterEach, describe, expect, it, vi } from "vitest";
import { computed } from "vue";
import { getLocale, locale, setLocale, t } from "../../src/ui/i18n";
import { de } from "../../src/ui/i18n/de";
import { en } from "../../src/ui/i18n/en";

afterEach(() => setLocale("en"));

describe("i18n, locale-erkennung", () => {
  it("startet fest mit 'en' unabhängig von navigator.language", async () => {
    expect(getLocale()).toBe("en");
    vi.stubGlobal("navigator", { language: "de-DE" });
    vi.resetModules();
    try {
      const fresh = await import("../../src/ui/i18n");
      expect(fresh.getLocale()).toBe("en");
      expect(fresh.locale.value).toBe("en");
    } finally {
      vi.unstubAllGlobals();
      vi.resetModules();
    }
  });

  it("setLocale wechselt die aktive locale", () => {
    setLocale("de");
    expect(getLocale()).toBe("de");
    setLocale("en");
    expect(getLocale()).toBe("en");
  });

  it("setLocale aktualisiert document.documentElement.lang (auch zur laufzeit)", () => {
    setLocale("en");
    expect(document.documentElement.lang).toBe("en");
    setLocale("de");
    expect(document.documentElement.lang).toBe("de");
  });

  it("locale ist reaktiv: computed-texte und html-lang folgen setLocale sofort", () => {
    setLocale("en");
    const cancelLabel = computed(() => t("common.cancel"));
    expect(locale.value).toBe("en");
    expect(cancelLabel.value).toBe(en.common.cancel);
    expect(document.documentElement.lang).toBe("en");

    setLocale("de");
    expect(locale.value).toBe("de");
    expect(cancelLabel.value).toBe(de.common.cancel);
    expect(document.documentElement.lang).toBe("de");
  });
});

describe("i18n, key-lookup", () => {
  it("t('common.cancel') liefert den de-string", () => {
    setLocale("de");
    expect(t("common.cancel")).toBe(de.common.cancel);
  });

  it("t('common.cancel') liefert den en-string", () => {
    setLocale("en");
    expect(t("common.cancel")).toBe(en.common.cancel);
  });

  it("nested keys werden korrekt aufgelöst", () => {
    setLocale("de");
    expect(t("cleanup.searchButton")).toBe(de.cleanup.searchButton);
  });

  it("tief verschachtelte keys (3 ebenen) funktionieren", () => {
    // Status-Labels liegen unter `proton`; Test über Dot-Pfad.
    setLocale("de");
    expect(t("phase.downloading")).toBe(de.phase.downloading);
  });

  it("unbekannter key fällt auf den key-namen selbst zurück (sichtbar im UI)", () => {
    // wir können keinen echten unbekannten key über die typsicherheit testen
    // also übergeben wir einen string, der zwar gültig aussieht, aber nicht
    // existiert (cast zu Key umgeht den TS-check). der vertrag ist:
    // "letzter ausweg ist der key als literal".
    const fakeKey = "does.not.exist" as unknown as Parameters<typeof t>[0];
    expect(t(fakeKey)).toBe("does.not.exist");
  });
});

describe("i18n, interpolation", () => {
  it("einzelner platzhalter {n}", () => {
    setLocale("de");
    expect(t("library.gamesCount", { n: 5 })).toBe("/ 5 spiele");
  });

  it("mehrere platzhalter im selben string", () => {
    setLocale("de");
    expect(t("cleanup.selectedInfo", { n: 28, size: "14.2 GB" })).toBe("28 ausgewählt · 14.2 GB");
  });

  it("fehlender parameter: platzhalter bleibt sichtbar stehen", () => {
    setLocale("de");
    // {n} fehlt im params-objekt
    expect(t("library.gamesCount", {})).toBe("/ {n} spiele");
  });

  // T-09: die beiden wortgleichen en-interpolations-Assertions ("… selected · …"
  // und gamesCount {n:0}) wurden entfernt; die stärkere en-Abdeckung (mehrere
  // Keys, n:0 und n:42) liegt in tests/ui/i18n-en.test.ts, hier bleibt die
  // de-seite plus der sichtbare-platzhalter-fall.
});

describe("i18n, fallback (vertrag)", () => {
  it("de und en haben das gleiche key-set (review-pflicht: volle abdeckung)", () => {
    // struktur-sync: jede locale muss jeden key haben, sonst läuft der
    // lookup ins leere. hier wird die form (keys) verglichen, nicht die werte.
    const flat = (obj: unknown, prefix = ""): string[] => {
      if (obj == null || typeof obj !== "object") return [];
      return Object.entries(obj as Record<string, unknown>).flatMap(([k, v]) => {
        const path = prefix ? `${prefix}.${k}` : k;
        if (typeof v === "string") return [path];
        if (typeof v === "object" && v !== null) return flat(v, path);
        return [];
      });
    };
    const deKeys = flat(de).sort();
    const enKeys = flat(en).sort();
    expect(enKeys).toEqual(deKeys);
  });

  it("de und en haben pro key dieselben interpolations-platzhalter", () => {
    const flat = (obj: unknown, prefix = ""): Record<string, string> => {
      if (obj == null || typeof obj !== "object") return {};
      return Object.entries(obj as Record<string, unknown>).reduce<Record<string, string>>(
        (values, [k, v]) => {
          const path = prefix ? `${prefix}.${k}` : k;
          if (typeof v === "string") values[path] = v;
          else Object.assign(values, flat(v, path));
          return values;
        },
        {},
      );
    };
    const placeholders = (value: string): string[] =>
      [...value.matchAll(/\{(\w+)\}/g)].map((match) => match[1] ?? "").sort();
    const deValues = flat(de);
    const enValues = flat(en);

    expect(Object.keys(enValues).sort()).toEqual(Object.keys(deValues).sort());
    for (const key of Object.keys(deValues)) {
      expect(placeholders(enValues[key] ?? "")).toEqual(placeholders(deValues[key] ?? ""));
    }
  });
});

describe("Zuordnungsanalyse-Wording", () => {
  it("entfernt mappingHint und bewahrt die Grenzen in beiden Sprachen", () => {
    for (const locale of [de, en]) {
      expect(locale.proton).not.toHaveProperty("mappingHint");
      const values = [
        ...Object.values(locale.proton),
        ...Object.values(locale.explain.topics.explicitMappingCount),
        ...Object.values(locale.explain.topics.geDeleteScope),
      ];
      for (const text of values) {
        expect(text).not.toMatch(
          /ist ungenutzt|is unused|kann gelöscht werden|safe to delete|verschwendet|wasted|Bereinigung empfohlen/i,
        );
      }
    }
  });

  it("verbietet Behauptungen ueber tatsaechlichen Start im Prefix-Formatstand-Wording (Roadmap P)", () => {
    for (const locale of [de, en]) {
      const values = [
        ...Object.values(locale.drawer),
        ...Object.values(locale.proton),
        ...Object.values(locale.filter),
        ...Object.values(locale.explain.topics.prefixFormatState),
      ];
      for (const text of values) {
        expect(text).not.toMatch(
          /tatsächlich gestartet|zuletzt sicher ausgeführt|actually launched|confirmed last launch/i,
        );
      }
    }
  });
});
