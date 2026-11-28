// @vitest-environment happy-dom

import { mount } from "@vue/test-utils";
import { describe, expect, it } from "vitest";
import CleanupRow from "../../src/ui/components/CleanupRow.vue";

describe("CleanupRow Spielstands-Hinweis", () => {
  it.each(["found", "empty", "unknown"] as const)(
    "zeigt saveHint im Zustand %s sichtbar ohne Hover-only",
    (tone) => {
      const wrapper = mount(CleanupRow, {
        props: {
          label: "Portal 2",
          path: "/steam/steamapps/compatdata/620",
          shortPath: "…/compatdata/620",
          sizeText: "10 MB",
          selected: false,
          saveHint: "Hinweis-Text",
          saveHintTone: tone,
        },
      });
      const badge = wrapper.get('[data-testid="orphan-save-hint"]');
      expect(badge.text()).toBe("Hinweis-Text");
      expect(badge.classes()).toContain(`rsave--${tone}`);
      expect(badge.classes()).not.toContain("sr-only");
    },
  );

  it("rendert ohne saveHint kein Hinweis-Element", () => {
    const wrapper = mount(CleanupRow, {
      props: {
        label: "Portal 2",
        path: "/steam/steamapps/shadercache/620",
        shortPath: "…/shadercache/620",
        sizeText: "10 MB",
        selected: false,
      },
    });
    expect(wrapper.find('[data-testid="orphan-save-hint"]').exists()).toBe(false);
  });
});
