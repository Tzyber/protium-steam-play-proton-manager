import { resolve } from "node:path";
import { mergeConfig } from "vitest/config";
import shared from "../vitest.shared.js";

// Stryker mutiert nur src/core/** und fuenf reine UI-Helfer (keine .vue-Dateien).
// Diese Config schliesst langsame happy-dom-Vue-Mount-Tests aus, damit static
// mutants nicht bei jedem Lauf alle 129 Testdateien samt DOM booten.
// `mirrored-ts-codes.source.test.ts` liest alle Quelltexte unter `src` aus;
// im Stryker-Sandbox sind sie instrumentiert, die Spiegel-Ableitung faende dort
// nur einen Teil der Codes. Die Laufzeit-Spiegeltests in
// `mirrored-constants.test.ts` bleiben dagegen aktiv; der Quellscan laeuft
// unveraendert im normalen `test`- und `check`-Job.
export default mergeConfig(shared, {
  root: resolve(import.meta.dirname, ".."),
  test: {
    exclude: ["tests/security/mirrored-ts-codes.source.test.ts"],
    include: [
      "tests/core/**/*.test.ts",
      "tests/security/**/*.test.ts",
      "tests/ui/cleanupHelpers.test.ts",
      "tests/ui/cleanupStore*.test.ts",
      "tests/ui/configStore.test.ts",
      "tests/ui/confirmStore.test.ts",
      "tests/ui/consequences.test.ts",
      "tests/ui/deleteFlow.test.ts",
      "tests/ui/formatError.test.ts",
      "tests/ui/ports.test.ts",
      "tests/ui/protonStore*.test.ts",
      "tests/ui/scanStore*.test.ts",
      "tests/ui/sizeSummary.test.ts",
    ],
  },
});
