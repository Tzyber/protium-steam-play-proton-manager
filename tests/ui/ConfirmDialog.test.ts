// @vitest-environment happy-dom

import { mount } from "@vue/test-utils";
import { afterEach, describe, expect, it } from "vitest";
import { nextTick } from "vue";
import ConfirmDialog from "../../src/ui/components/ConfirmDialog.vue";

afterEach(() => {
  document.body.innerHTML = "";
});

describe("ConfirmDialog busy", () => {
  it("deaktiviert aktionen und ignoriert click, Escape und backdrop", async () => {
    const wrapper = mount(ConfirmDialog, {
      props: { title: "löschen?", busy: true },
    });

    const buttons = document.body.querySelectorAll<HTMLButtonElement>(".dialog button");
    expect(buttons).toHaveLength(2);
    expect(Array.from(buttons).every((button) => button.disabled)).toBe(true);

    buttons[0]?.click();
    buttons[1]?.click();
    const dialog = document.body.querySelector<HTMLElement>(".dialog");
    dialog?.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
    document.body.querySelector<HTMLElement>(".backdrop")?.click();

    expect(wrapper.emitted("confirm")).toBeUndefined();
    expect(wrapper.emitted("cancel")).toBeUndefined();
  });
});

describe("ConfirmDialog fokus und escape", () => {
  it("fokussiert beim öffnen das erste fokussierbare element im dialog", async () => {
    mount(ConfirmDialog, { props: { title: "löschen?" } });
    await nextTick();

    const active = document.activeElement;
    expect(active instanceof HTMLElement).toBe(true);
    expect(active?.classList.contains("btn")).toBe(true);
  });

  it("escape ohne busy emittiert cancel und stoppt die propagation", async () => {
    const wrapper = mount(ConfirmDialog, { props: { title: "löschen?" } });
    const dialog = document.body.querySelector<HTMLElement>(".dialog");
    let propagated = false;
    document.body.addEventListener(
      "keydown",
      () => {
        propagated = true;
      },
      { once: true },
    );

    dialog?.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));

    expect(wrapper.emitted("cancel")).toHaveLength(1);
    expect(propagated).toBe(false); // stopPropagation: kein drawer/global-handler
  });

  it("vergibt bei mehreren gleichzeitig gemounteten Dialogen eindeutige aria-IDs", () => {
    const first = mount(ConfirmDialog, { props: { title: "Erster?" } });
    const second = mount(ConfirmDialog, { props: { title: "Zweiter?" } });

    const dialogs = document.body.querySelectorAll<HTMLElement>('[role="dialog"]');
    expect(dialogs).toHaveLength(2);
    const firstLabel = dialogs[0]?.getAttribute("aria-labelledby");
    const secondLabel = dialogs[1]?.getAttribute("aria-labelledby");
    const firstDesc = dialogs[0]?.getAttribute("aria-describedby");
    const secondDesc = dialogs[1]?.getAttribute("aria-describedby");
    expect(firstLabel).toBeTruthy();
    expect(secondLabel).toBeTruthy();
    expect(firstLabel).not.toBe(secondLabel);
    expect(firstDesc).not.toBe(secondDesc);

    first.unmount();
    second.unmount();
  });
});
