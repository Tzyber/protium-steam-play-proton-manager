// @vitest-environment happy-dom

import { mount } from "@vue/test-utils";
import { afterEach, describe, expect, it } from "vitest";
import { nextTick } from "vue";
import TabList, { type TabItem } from "../../src/ui/components/TabList.vue";

const TABS: TabItem[] = [
  { id: "one", label: "Eins", count: 2 },
  { id: "two", label: "Zwei", count: 0 },
  { id: "three", label: "Drei" },
];

const mounted: { unmount: () => void }[] = [];

function mountList(overrides: { modelValue?: string; tabs?: readonly TabItem[] } = {}) {
  const wrapper = mount(TabList, {
    props: {
      tabs: overrides.tabs ?? TABS,
      modelValue: overrides.modelValue ?? "one",
      idPrefix: "cv",
      "aria-label": "Tabs",
    },
    attachTo: document.body,
  });
  mounted.push(wrapper);
  return wrapper;
}

afterEach(() => {
  for (const wrapper of mounted.splice(0)) wrapper.unmount();
  document.body.innerHTML = "";
});

describe("TabList", () => {
  it("rendert tablist, tabs, aria-verknüpfung und optionale zähler", () => {
    const wrapper = mountList();
    const tablist = wrapper.get('[role="tablist"]');
    expect(tablist.attributes("aria-label")).toBe("Tabs");

    const first = wrapper.get("#cv-tab-one");
    expect(first.attributes("role")).toBe("tab");
    expect(first.attributes("aria-selected")).toBe("true");
    expect(first.attributes("aria-controls")).toBe("cv-panel-one");
    expect(first.attributes("aria-describedby")).toBeUndefined();
    expect(first.attributes("tabindex")).toBe("0");
    expect(first.classes()).toContain("on");
    expect(first.get(".tab-count").text()).toBe("2");

    const second = wrapper.get("#cv-tab-two");
    expect(second.attributes("aria-selected")).toBe("false");
    expect(second.attributes("tabindex")).toBe("-1");
    expect(second.get(".tab-count").text()).toBe("0");

    const third = wrapper.get("#cv-tab-three");
    expect(third.find(".tab-count").exists()).toBe(false);
  });

  it("kennzeichnet versteckte fehler mit dot, sr-only-text und aria-describedby", () => {
    const wrapper = mountList({
      tabs: [
        ...TABS.slice(0, 2),
        {
          id: "three",
          label: "Drei",
          count: 1,
          unseenError: true,
          unseenErrorLabel: "Fehler auf diesem Tab",
        },
      ],
    });

    const tab = wrapper.get("#cv-tab-three");
    expect(tab.attributes("aria-describedby")).toBe("cv-tab-error-three");
    expect(tab.find(".tab-error-dot").attributes("aria-hidden")).toBe("true");
    expect(tab.get("#cv-tab-error-three").classes()).toContain("sr-only");
    expect(tab.get("#cv-tab-error-three").text()).toBe("Fehler auf diesem Tab");
  });

  it("emittiert update:modelValue bei klick und pfeiltasten-navigation mit fokus", async () => {
    const wrapper = mountList();
    await wrapper.get("#cv-tab-two").trigger("click");
    expect(wrapper.emitted("update:modelValue")?.[0]).toEqual(["two"]);

    const first = wrapper.get("#cv-tab-one");
    await first.trigger("keydown", { key: "ArrowRight" });
    expect(wrapper.emitted("update:modelValue")?.[1]).toEqual(["two"]);
    await nextTick();
    expect(document.activeElement).toBe(wrapper.get("#cv-tab-two").element);

    await first.trigger("keydown", { key: "End" });
    expect(wrapper.emitted("update:modelValue")?.[2]).toEqual(["three"]);
    await nextTick();
    expect(document.activeElement).toBe(wrapper.get("#cv-tab-three").element);

    await first.trigger("keydown", { key: "ArrowLeft" });
    expect(wrapper.emitted("update:modelValue")?.[3]).toEqual(["three"]);

    const count = wrapper.emitted("update:modelValue")?.length ?? 0;
    await first.trigger("keydown", { key: "Enter" });
    expect(wrapper.emitted("update:modelValue")?.length ?? 0).toBe(count);
  });
});
