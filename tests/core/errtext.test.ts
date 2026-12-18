import { describe, expect, it } from "vitest";
import { ProtiumError, SteamRunningError } from "../../src/core/errors.js";
import { errText, parseError } from "../../src/core/errtext.js";

describe("errtext und parseError (B1)", () => {
  it("errText extrahiert Fehlermeldungen konsistent", () => {
    expect(errText("roher fehler")).toBe("roher fehler");
    expect(errText(new Error("fehler im objekt"))).toBe("fehler im objekt");
    expect(errText({ code: "steam-running" })).toBe("steam-running");
    expect(errText({ code: "unreadable", detail: "EACCES" })).toBe("unreadable: EACCES");
    expect(errText({ code: "incomplete", detail: "" })).toBe("incomplete");
    expect(errText(123)).toBe("123");
  });

  it("parseError liest den Code, nicht den Meldungstext", () => {
    expect(parseError("steam-running").kind).toBe("blocked");
    expect(parseError("steam-not-found").kind).toBe("not-found");
    expect(parseError("handler-unavailable").kind).toBe("unavailable");
    expect(parseError("blocked-location").kind).toBe("blocked");
    expect(parseError("unreadable").kind).toBe("unreadable");
    expect(parseError("incomplete").kind).toBe("incomplete");
  });

  it("parseError trennt Code und Detail", () => {
    const parsed = parseError("size-limit-exceeded: libraryfolders.vdf");
    expect(parsed.kind).toBe("incomplete");
    expect(parsed.code).toBe("size-limit-exceeded");
    expect(parsed.detail).toBe("libraryfolders.vdf");
  });

  it("parseError klassifiziert die live-ablehnungen der löschinspektion", () => {
    // N9: diese sicherheitsrelevanten Ablehnungen trugen früher nur einen
    // englischen Satz und landeten als "unknown" in der oberfläche.
    expect(parseError("not-an-orphan").kind).toBe("blocked");
    expect(parseError("library-not-listed").kind).toBe("blocked");
    expect(parseError("not-a-managed-tool").kind).toBe("blocked");
    expect(parseError("invalid-id").kind).toBe("unknown");

    const parsed = parseError('not-an-orphan: game "Portal" (400) is currently installed');
    expect(parsed.code).toBe("not-an-orphan");
    expect(parsed.kind).toBe("blocked");
    expect(parsed.detail).toBe('game "Portal" (400) is currently installed');
  });

  it("token-unknown ist blockiert, invalid-id bleibt unknown (5.8)", () => {
    // Ein unbekanntes oder verdrängtes Lösch-Token ist eine Blockade; ein
    // syntaktisch falsches Token bleibt dagegen unklar.
    expect(parseError("token-unknown").kind).toBe("blocked");
    expect(parseError("token-unknown").code).toBe("token-unknown");

    const parsed = parseError("token-unknown: verdrängt");
    expect(parsed.kind).toBe("blocked");
    expect(parsed.detail).toBe("verdrängt");
    expect(parseError("invalid-id").kind).toBe("unknown");
  });

  it("steam-check-unavailable ist nicht prüfbar, nicht blockiert (P8)", () => {
    // Der Steam-Check darf einen unbekannten Status nie als "läuft" oder
    // "läuft nicht" ausgeben; er trägt eine eigene klasse.
    const parsed = parseError("steam-check-unavailable: /proc");
    expect(parsed.code).toBe("steam-check-unavailable");
    expect(parsed.kind).toBe("unavailable");
    expect(parsed.detail).toBe("/proc");
  });

  it("unbekannte Texte bleiben unknown, ohne zu raten", () => {
    // Ein alter englischer Satz ist kein Code und wird nicht klassifiziert.
    const parsed = parseError("steam is running, write refused");
    expect(parsed.kind).toBe("unknown");
    expect(parsed.code).toBe("unknown");
    expect(parseError(null).kind).toBe("unknown");
  });

  it("prototyp-schlüssel wie constructor sind kein code", () => {
    expect(parseError("constructor: boom")).toEqual({
      kind: "unknown",
      code: "unknown",
      message: "constructor: boom",
    });
  });

  it("ProtiumError behaelt Klasse, Code und Detail", () => {
    const parsed = parseError(new SteamRunningError("write"));
    expect(parsed.kind).toBe("blocked");
    expect(parsed.code).toBe("steam-running");
    expect(parsed.detail).toBe("write");
  });

  it("parseError akzeptiert strukturierte { code, detail? }-Objekte", () => {
    expect(parseError({ code: "steam-running" })).toEqual({
      kind: "blocked",
      code: "steam-running",
      message: "steam-running",
    });

    expect(parseError({ code: "unreadable", detail: "EACCES" })).toEqual({
      kind: "unreadable",
      code: "unreadable",
      message: "unreadable: EACCES",
      detail: "EACCES",
    });

    expect(
      parseError({ code: "incomplete", detail: "2 directories could not be removed" }),
    ).toEqual({
      kind: "incomplete",
      code: "incomplete",
      message: "incomplete: 2 directories could not be removed",
      detail: "2 directories could not be removed",
    });

    expect(parseError({ code: "constructor" })).toEqual({
      kind: "unknown",
      code: "unknown",
      message: "constructor",
    });

    expect(parseError({ code: "unknown-future-code", detail: "foo" })).toEqual({
      kind: "unknown",
      code: "unknown",
      message: "unknown-future-code: foo",
    });

    expect(parseError({ code: "incomplete", detail: "" })).toEqual({
      kind: "incomplete",
      code: "incomplete",
      message: "incomplete",
    });

    const errorWithCode = Object.assign(new Error("boom"), { code: "steam-running" });
    expect(parseError(errorWithCode)).toEqual({
      kind: "unknown",
      code: "unknown",
      message: "boom",
    });
  });
});

describe("errText", () => {
  it("string-rejection (tauri invoke) bleibt erhalten", () => {
    expect(errText("scope-fehler: forbidden path")).toBe("scope-fehler: forbidden path");
  });
  it("Error → message", () => {
    expect(errText(new Error("kaputt"))).toBe("kaputt");
  });
  it("sonstiges → String()", () => {
    expect(errText(42)).toBe("42");
    expect(errText(null)).toBe("null");
    expect(errText(undefined)).toBe("undefined");
  });
  it("erkennt die write-gate-ablehnung am Code", () => {
    expect(parseError("steam-running").code).toBe("steam-running");
    expect(parseError("steam-running").kind).toBe("blocked");
    expect(parseError(new Error("scope-fehler")).code).toBe("unknown");
  });
  it("erkennt den bereits existierenden zielordner am Code", () => {
    expect(parseError("tool-already-exists: target directory").code).toBe("tool-already-exists");
    expect(parseError("install kaputt").code).toBe("unknown");
  });

  it("klassifiziert spezifische write- und rename-fehlercodes (R1)", () => {
    expect(parseError("cross-device").kind).toBe("blocked");
    expect(parseError("no-space").kind).toBe("unavailable");
    expect(parseError("permission-denied").kind).toBe("blocked");
    expect(parseError("read-only-fs").kind).toBe("blocked");
    expect(parseError("rename-unsupported").kind).toBe("blocked");
  });

  it("bewahrt ProtiumError-Details und klassifiziert alle TS-only-Codes (C1)", () => {
    expect(errText(new ProtiumError("unreadable", "vdf-limit", "vdf-limit", "too deep"))).toBe(
      "vdf-limit: too deep",
    );
    expect(errText(new ProtiumError("unreadable", "vdf-limit", "vdf-limit"))).toBe("vdf-limit");
    expect(errText(new ProtiumError("unreadable", "vdf-limit", "vdf-limit", ""))).toBe("vdf-limit");

    expect(parseError("vdf-limit: too deep")).toEqual({
      kind: "unreadable",
      code: "vdf-limit",
      detail: "too deep",
      message: "vdf-limit: too deep",
    });
    expect(parseError("invalid-environment-snapshot").kind).toBe("unreadable");
    expect(parseError("manifest-invalid-vdf").kind).toBe("unreadable");
    expect(parseError("no-scan-result").kind).toBe("not-found");
    expect(parseError("no-steam-account").kind).toBe("not-found");
  });
});
