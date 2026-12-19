import { existsSync, readdirSync, readFileSync, statSync } from "node:fs";
import { join, resolve } from "node:path";
import { describe, expect, it } from "vitest";

const REPO_ROOT = resolve(import.meta.dirname, "../..");
const COPYRIGHT_PATH = join(REPO_ROOT, "src-tauri/packaging/copyright");
const TAURI_CONF_PATH = join(REPO_ROOT, "src-tauri/tauri.conf.json");
const FONTS_DIR = join(REPO_ROOT, "src/fonts");

const FONT_FAMILY_OWNERS: ReadonlyArray<{ prefix: string; copyrightLine: string }> = [
  { prefix: "inter-", copyrightLine: "2016 The Inter Project Authors" },
  { prefix: "saira-", copyrightLine: "2020 The Saira Project Authors" },
  { prefix: "space-mono-", copyrightLine: "2016 The Space Mono Project Authors" },
];

const EXPECTED_OFL_MARKERS = [
  "SIL OPEN FONT LICENSE Version 1.1 - 26 February 2007",
  "PERMISSION & CONDITIONS",
  "TERMINATION",
  "DISCLAIMER",
  "OTHER DEALINGS IN THE FONT SOFTWARE.",
];

const DEP5_FORMAT_URL = "https://www.debian.org/doc/packaging-manuals/copyright-format/1.0/";

interface Dep5Stanza {
  fields: Map<string, string>;
}

function parseDep5Stanzas(content: string): Dep5Stanza[] {
  const blocks = content
    .trim()
    .split(/\r?\n[ \t]*\r?\n/)
    .filter((block) => block.trim().length > 0);

  return blocks.map((block) => {
    const fields = new Map<string, string>();
    let currentKey: string | null = null;

    for (const line of block.split(/\r?\n/)) {
      if (/^[ \t]/.test(line)) {
        if (currentKey !== null) {
          const prev = fields.get(currentKey) ?? "";
          fields.set(currentKey, prev.length > 0 ? `${prev}\n${line}` : line);
        }
        continue;
      }

      const colonIndex = line.indexOf(":");
      if (colonIndex <= 0) continue;

      const key = line.slice(0, colonIndex).trim().toLowerCase();
      const value = line.slice(colonIndex + 1).trim();
      currentKey = key;
      fields.set(key, value);
    }

    return { fields };
  });
}

function getLicenseShortName(stanza: Dep5Stanza): string {
  const raw = stanza.fields.get("license") ?? "";
  return (raw.split(/\r?\n/)[0] ?? "").trim();
}

function listFontFiles(): string[] {
  expect(existsSync(FONTS_DIR), "Verzeichnis src/fonts muss existieren").toBe(true);
  expect(statSync(FONTS_DIR).isDirectory(), "src/fonts muss ein Verzeichnis sein").toBe(true);

  const fontFiles = readdirSync(FONTS_DIR)
    .filter((entry) => !entry.startsWith("."))
    .sort();

  expect(fontFiles.length, "src/fonts muss mindestens eine Font-Datei enthalten").toBeGreaterThan(
    0,
  );
  for (const file of fontFiles) {
    expect(file.endsWith(".ttf"), `Unerwartete Dateiendung in src/fonts: ${file}`).toBe(true);
  }
  return fontFiles;
}

describe("src-tauri/packaging/copyright", () => {
  it("bundelt packaging/copyright über src-tauri/tauri.conf.json für alle Linux-Targets", () => {
    const rawConfig = readFileSync(TAURI_CONF_PATH, "utf8");
    const config = JSON.parse(rawConfig) as {
      bundle?: {
        targets?: string[];
        linux?: Record<string, { files?: Record<string, string> }>;
      };
    };

    const targets = config.bundle?.targets ?? [];
    expect(targets.length).toBeGreaterThan(0);

    for (const target of targets) {
      const filesMap = config.bundle?.linux?.[target]?.files;
      expect(
        filesMap?.["/usr/share/doc/protium/copyright"],
        `Target ${target} muss packaging/copyright bundeln`,
      ).toBe("packaging/copyright");
    }
  });

  it("deklariert DEP-5-Format und die OFL-1.1-Stanza Files: src/fonts/* hinter Files: *", () => {
    listFontFiles();

    const rawCopyright = readFileSync(COPYRIGHT_PATH, "utf8");
    const stanzas = parseDep5Stanzas(rawCopyright);
    expect(stanzas[0]?.fields.get("format")).toBe(DEP5_FORMAT_URL);

    const lastWildcardIndex = stanzas.reduce((lastIdx, stanza, idx) => {
      const patterns = (stanza.fields.get("files") ?? "").split(/\s+/).filter(Boolean);
      return patterns.includes("*") ? idx : lastIdx;
    }, -1);
    expect(lastWildcardIndex).toBeGreaterThanOrEqual(0);

    const oflFilesIndex = stanzas.findIndex(
      (stanza) => stanza.fields.has("files") && getLicenseShortName(stanza) === "OFL-1.1",
    );
    expect(oflFilesIndex).toBeGreaterThanOrEqual(0);

    // In DEP-5 überschreibt die spätere Stanza die allgemeine Files: *-Stanza.
    expect(oflFilesIndex).toBeGreaterThan(lastWildcardIndex);

    const oflStanza = stanzas[oflFilesIndex];
    const oflFiles = (oflStanza?.fields.get("files") ?? "").split(/\s+/).filter(Boolean);
    expect(oflFiles).toContain("src/fonts/*");
    expect(rawCopyright).not.toContain("src/ui/fonts/*");
  });

  it("listet Jahr und Inhaber jeder gebündelten Font-Familie samt vollständigem OFL-1.1-Lizenztext", () => {
    const fontFiles = listFontFiles();

    const expectedEntries = new Set<string>();
    for (const file of fontFiles) {
      const family = FONT_FAMILY_OWNERS.find((entry) => file.startsWith(entry.prefix));
      expect(
        family,
        `Unbekannte Font-Familie für ${file}: bitte Copyright-Inhaber zuordnen`,
      ).toBeDefined();
      if (family) {
        expectedEntries.add(family.copyrightLine);
      }
    }

    const rawCopyright = readFileSync(COPYRIGHT_PATH, "utf8");
    const stanzas = parseDep5Stanzas(rawCopyright);
    const oflStanza = stanzas.find(
      (stanza) => stanza.fields.has("files") && getLicenseShortName(stanza) === "OFL-1.1",
    );
    expect(oflStanza).toBeDefined();

    const copyrightBlock = oflStanza?.fields.get("copyright") ?? "";
    for (const expectedLine of expectedEntries) {
      expect(
        copyrightBlock,
        `Copyright-Eintrag "${expectedLine}" fehlt in der OFL-1.1-Stanza`,
      ).toContain(expectedLine);
    }

    const licenseText = stanzas
      .filter((stanza) => getLicenseShortName(stanza) === "OFL-1.1")
      .map((stanza) => stanza.fields.get("license") ?? "")
      .join("\n");
    for (const marker of EXPECTED_OFL_MARKERS) {
      expect(licenseText, `Volltext-Marker "${marker}" fehlt in OFL-1.1-Lizenz`).toContain(marker);
    }
  });
});
