import { afterEach, describe, expect, it } from "vitest";
import { compatOptions } from "../../src/ui/gameConfig";
import { setLocale, t } from "../../src/ui/i18n";
import { customTool, game, scanResult } from "../support/factories";

afterEach(() => setLocale("en"));

describe("compatOptions", () => {
  it("schließt Tool-Ordner ohne brauchbare VDF aus dem Auswahlmenü aus", () => {
    const result = scanResult({
      compatToolsInstalled: [
        { ...customTool("broken-dir"), steamUsable: false },
        customTool("GE-Proton9-27", { displayName: "GE Proton 9-27" }),
      ],
    });

    const options = compatOptions(
      result,
      game({ compatTool: "default", compatToolSource: "default" }),
    );

    expect(options).toEqual([
      { value: "__default__", label: t("drawer.compatDefault") },
      { value: "GE-Proton9-27", label: "GE Proton 9-27" },
    ]);
  });

  it("zeigt eine explizite Zuordnung auf Verzeichnisnamen oder unbrauchbare Ordner als nicht erkannt", () => {
    const result = scanResult({
      compatToolsInstalled: [
        customTool("dir-name", { internalName: "internal-name", displayName: "Real Tool" }),
        { ...customTool("broken-dir"), steamUsable: false },
      ],
    });

    const byDirName = compatOptions(
      result,
      game({ compatTool: "dir-name", compatToolSource: "explicit" }),
    );
    expect(byDirName.find((o) => o.value === "dir-name")?.label).toBe(
      t("drawer.notRecognized", { name: "dir-name" }),
    );

    const byBroken = compatOptions(
      result,
      game({ compatTool: "broken-dir", compatToolSource: "explicit" }),
    );
    expect(byBroken.find((o) => o.value === "broken-dir")?.label).toBe(
      t("drawer.notRecognized", { name: "broken-dir" }),
    );
  });
});
