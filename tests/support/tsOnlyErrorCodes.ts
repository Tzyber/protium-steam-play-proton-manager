import type { ProtiumErrorKind } from "../../src/core/errors.js";

/** Erwartete Fehlercodes, die ausschließlich auf der TypeScript-Seite entstehen
 *  und nicht in `src-tauri/src/commands/errcode.rs` stehen.
 *  Geteilt zwischen den Laufzeit-Spiegeltests (`mirrored-constants.test.ts`)
 *  und dem Quellscan (`mirrored-ts-codes.source.test.ts`). */
export const TS_ONLY_ERROR_CODES: Record<string, ProtiumErrorKind> = {
  "size-invalid": "incomplete",
  "size-missing": "incomplete",
  "manifest-missing-appstate": "unreadable",
  "manifest-invalid-appid": "incomplete",
  "manifest-invalid-vdf": "unreadable",
  "vdf-limit": "unreadable",
  "invalid-environment-snapshot": "unreadable",
  "no-scan-result": "not-found",
  "no-steam-account": "not-found",
  "bulk-busy": "blocked",
};
