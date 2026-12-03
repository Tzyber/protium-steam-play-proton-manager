import { describe, expect, it } from "vitest";
import {
  buildCompatToolBulkPlan,
  buildLaunchOptionsBulkPlan,
  MAX_BULK_WRITE_ENTRIES,
} from "../../src/core/bulkPreview.js";
import { MAX_APP_ID } from "../../src/core/guards.js";
import { game } from "../support/factories";

describe("buildCompatToolBulkPlan", () => {
  it("berechnet Vorschauzeilen und sendet nur geänderte Einträge exakt passend zum Diff", () => {
    const games = [
      game({ appId: 620, name: "Portal 2", compatTool: "default", compatToolSource: "default" }),
      game({
        appId: 730,
        name: "Counter-Strike 2",
        compatTool: "GE-Proton9-27",
        compatToolSource: "explicit",
      }),
      game({
        appId: 570,
        name: "Dota 2",
        compatTool: "proton_9",
        compatToolSource: "explicit",
      }),
    ];

    const plan = buildCompatToolBulkPlan(games, "GE-Proton9-27");

    expect(plan.rows).toEqual([
      {
        appId: 620,
        name: "Portal 2",
        currentValue: "default",
        nextValue: "GE-Proton9-27",
        changed: true,
      },
      {
        appId: 730,
        name: "Counter-Strike 2",
        currentValue: "GE-Proton9-27",
        nextValue: "GE-Proton9-27",
        changed: false,
      },
      {
        appId: 570,
        name: "Dota 2",
        currentValue: "proton_9",
        nextValue: "GE-Proton9-27",
        changed: true,
      },
    ]);
    expect(plan.changedCount).toBe(2);
    expect(plan.entries).toEqual([
      { appId: 620, toolName: "GE-Proton9-27" },
      { appId: 570, toolName: "GE-Proton9-27" },
    ]);
    // Vorschau-Diff stimmt exakt mit Payload überein
    expect(plan.rows.filter((row) => row.changed).map((row) => row.appId)).toEqual(
      plan.entries.map((entry) => entry.appId),
    );
  });

  it("normalisiert null und 'default' auf Steam-Standard (toolName: null)", () => {
    const games = [
      game({
        appId: 620,
        name: "Portal 2",
        compatTool: "GE-Proton9-27",
        compatToolSource: "explicit",
      }),
      game({ appId: 730, name: "CS2", compatTool: "default", compatToolSource: "default" }),
    ];

    const fromNull = buildCompatToolBulkPlan(games, null);
    const fromDefault = buildCompatToolBulkPlan(games, "default");

    expect(fromNull).toEqual(fromDefault);
    expect(fromNull.changedCount).toBe(1);
    expect(fromNull.entries).toEqual([{ appId: 620, toolName: null }]);
    expect(fromNull.rows[0]?.nextValue).toBe("default");
    expect(fromNull.rows[1]?.changed).toBe(false);

    const fromEmpty = buildCompatToolBulkPlan(games, "");
    expect(fromEmpty).toEqual(fromNull);
    const fromWhitespace = buildCompatToolBulkPlan(games, "   ");
    expect(fromWhitespace).toEqual(fromNull);
  });

  it("filtert ungültige App-IDs (<= 0, > MAX_APP_ID, nicht-ganzzahlig) und dedupliziert Duplikate", () => {
    const games = [
      game({ appId: 0, name: "Global Zero" }),
      game({ appId: -5, name: "Negative" }),
      game({ appId: Number.NaN, name: "NaN" }),
      game({ appId: 1.5, name: "Float" }),
      game({ appId: MAX_APP_ID + 1, name: "Too Big" }),
      game({ appId: 620, name: "Portal 2 First", compatTool: "default" }),
      game({ appId: 620, name: "Portal 2 Duplicate", compatTool: "proton_9" }),
    ];

    const plan = buildCompatToolBulkPlan(games, "GE-Proton10-1");

    expect(plan.rows).toHaveLength(1);
    expect(plan.rows[0]?.appId).toBe(620);
    expect(plan.rows[0]?.name).toBe("Portal 2 First");
    expect(plan.entries).toEqual([{ appId: 620, toolName: "GE-Proton10-1" }]);
  });

  it("exportiert das Bulk-Limit passend zum Backend (500)", () => {
    expect(MAX_BULK_WRITE_ENTRIES).toBe(500);
  });
});

describe("buildLaunchOptionsBulkPlan", () => {
  it("replace ersetzt bestehende und leere Startoptionen und überspringt identische Werte", () => {
    const games = [
      game({ appId: 620, name: "Portal 2", launchOptions: "gamemoderun %command%" }),
      game({ appId: 730, name: "CS2", launchOptions: "MANGOHUD=1 %command%" }),
      game({ appId: 570, name: "Dota 2", launchOptions: undefined }),
    ];

    const plan = buildLaunchOptionsBulkPlan(games, "MANGOHUD=1 %command%", "replace");

    expect(plan.rows).toEqual([
      {
        appId: 620,
        name: "Portal 2",
        currentValue: "gamemoderun %command%",
        nextValue: "MANGOHUD=1 %command%",
        changed: true,
      },
      {
        appId: 730,
        name: "CS2",
        currentValue: "MANGOHUD=1 %command%",
        nextValue: "MANGOHUD=1 %command%",
        changed: false,
      },
      {
        appId: 570,
        name: "Dota 2",
        currentValue: "",
        nextValue: "MANGOHUD=1 %command%",
        changed: true,
      },
    ]);
    expect(plan.changedCount).toBe(2);
    expect(plan.entries).toEqual([
      { appId: 620, launchOptions: "MANGOHUD=1 %command%" },
      { appId: 570, launchOptions: "MANGOHUD=1 %command%" },
    ]);
  });

  it("replace mit leerem String löscht nur gesetzte Startoptionen", () => {
    const games = [
      game({ appId: 620, name: "Portal 2", launchOptions: "-novid" }),
      game({ appId: 730, name: "CS2", launchOptions: "" }),
    ];

    const plan = buildLaunchOptionsBulkPlan(games, "", "replace");

    expect(plan.changedCount).toBe(1);
    expect(plan.entries).toEqual([{ appId: 620, launchOptions: "" }]);

    const whitespacePlan = buildLaunchOptionsBulkPlan(games, "   \t  ", "replace");
    expect(whitespacePlan.changedCount).toBe(1);
    expect(whitespacePlan.rows[0]?.nextValue).toBe("");
    expect(whitespacePlan.rows[1]?.changed).toBe(false);
    expect(whitespacePlan.entries).toEqual([{ appId: 620, launchOptions: "" }]);
  });

  it("append trennt sauber mit einem Leerzeichen und vermeidet doppelte Leerzeichen", () => {
    const games = [
      game({ appId: 620, name: "Portal 2", launchOptions: "gamemoderun %command%" }),
      game({ appId: 730, name: "CS2", launchOptions: "gamemoderun %command%   " }),
      game({ appId: 570, name: "Dota 2", launchOptions: undefined }),
      game({ appId: 440, name: "TF2", launchOptions: "   " }),
    ];

    const plan = buildLaunchOptionsBulkPlan(games, "  -novid -dx11  ", "append");

    expect(plan.rows).toEqual([
      {
        appId: 620,
        name: "Portal 2",
        currentValue: "gamemoderun %command%",
        nextValue: "gamemoderun %command% -novid -dx11",
        changed: true,
      },
      {
        appId: 730,
        name: "CS2",
        currentValue: "gamemoderun %command%   ",
        nextValue: "gamemoderun %command% -novid -dx11",
        changed: true,
      },
      {
        appId: 570,
        name: "Dota 2",
        currentValue: "",
        nextValue: "-novid -dx11",
        changed: true,
      },
      {
        appId: 440,
        name: "TF2",
        currentValue: "   ",
        nextValue: "-novid -dx11",
        changed: true,
      },
    ]);
    expect(plan.changedCount).toBe(4);
    expect(plan.entries).toEqual([
      { appId: 620, launchOptions: "gamemoderun %command% -novid -dx11" },
      { appId: 730, launchOptions: "gamemoderun %command% -novid -dx11" },
      { appId: 570, launchOptions: "-novid -dx11" },
      { appId: 440, launchOptions: "-novid -dx11" },
    ]);
  });

  it("leerer oder nur aus Leerzeichen bestehender append ergibt keine Änderung", () => {
    const games = [
      game({ appId: 620, name: "Portal 2", launchOptions: "-novid" }),
      game({ appId: 730, name: "CS2", launchOptions: undefined }),
    ];

    for (const input of ["", "   ", "\t  "]) {
      const plan = buildLaunchOptionsBulkPlan(games, input, "append");
      expect(plan.changedCount).toBe(0);
      expect(plan.entries).toEqual([]);
      expect(plan.rows.every((row) => !row.changed)).toBe(true);
    }
  });

  it("verwirft ungültige App-IDs und Duplikate auch bei Startoptionen", () => {
    const games = [
      game({ appId: 0, name: "Zero", launchOptions: "" }),
      game({ appId: 620, name: "Portal 2", launchOptions: "" }),
      game({ appId: 620, name: "Portal 2 Dup", launchOptions: "-old" }),
    ];

    const plan = buildLaunchOptionsBulkPlan(games, "-novid", "replace");

    expect(plan.rows).toHaveLength(1);
    expect(plan.entries).toEqual([{ appId: 620, launchOptions: "-novid" }]);
  });
});
