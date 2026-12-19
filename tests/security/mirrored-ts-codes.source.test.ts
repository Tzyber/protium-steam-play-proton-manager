import { readdirSync, readFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { describe, expect, it } from "vitest";
import { TS_ONLY_ERROR_CODES } from "../support/tsOnlyErrorCodes.js";

// Auflösung über den dateistandort statt über das arbeitsverzeichnis (T-11):
// der testlauf darf nicht davon abhängen, aus welchem cwd vitest startet.
const repo = resolve(import.meta.dirname, "../..");

function collectSrcFiles(dir: string): string[] {
  const files: string[] = [];
  for (const entry of readdirSync(dir, { withFileTypes: true })) {
    const full = join(dir, entry.name);
    if (entry.isDirectory()) files.push(...collectSrcFiles(full));
    else if (entry.name.endsWith(".ts") || entry.name.endsWith(".vue")) files.push(full);
  }
  return files;
}

describe("TS-only-Fehlercodes aus src/", () => {
  // Aus dem Stryker-Lauf ausgenommen (siehe scripts/vitest.mutation.config.ts),
  // weil die Sandbox src/ instrumentiert und dieser Quellscan dort nur einen
  // Teil der Codes findet. Die Laufzeit-Spiegeltests fuer dieselben Codes
  // bleiben in mirrored-constants.test.ts aktiv.
  it("pinnt alle TS-only-Fehlercodes aus src/ exakt gegen die bekannte Liste (Q-03, C1)", () => {
    const errcode = readFileSync(join(repo, "src-tauri/src/commands/errcode.rs"), "utf8");
    const rustCodes = new Set(
      [...errcode.matchAll(/pub\(crate\) const [A-Z0-9_]+: &str = "([a-z0-9-]+)";/g)].map(
        (match) => match[1] ?? "",
      ),
    );
    const derivedTsCodes = new Set<string>();
    for (const file of collectSrcFiles(join(repo, "src"))) {
      const content = readFileSync(file, "utf8");
      for (const match of content.matchAll(
        /new\s+ProtiumError\(\s*["'][a-z-]+["']\s*,\s*["']([a-z0-9-]+)["']/g,
      )) {
        const code = match[1];
        if (code && !rustCodes.has(code)) derivedTsCodes.add(code);
      }
      for (const match of content.matchAll(/new\s+ManifestParseError\(\s*["']([a-z0-9-]+)["']/g)) {
        const code = match[1];
        if (code && !rustCodes.has(code)) derivedTsCodes.add(code);
      }
    }

    expect([...derivedTsCodes].sort()).toEqual(Object.keys(TS_ONLY_ERROR_CODES).sort());
  });
});
