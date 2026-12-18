// @vitest-environment happy-dom

import { mount } from "@vue/test-utils";
import { afterEach, describe, expect, it } from "vitest";
import { nextTick } from "vue";
import SelectBox from "../../src/ui/components/SelectBox.vue";
import { tabEvent } from "../support/dom";

const options = [
  { value: "one", label: "One" },
  { value: "two", label: "Two" },
];

afterEach(() => {
  document.body.innerHTML = "";
});

describe("SelectBox", () => {
  it("rendert stabile, eindeutige trigger- und listbox-ids", async () => {
    const first = mount(SelectBox, { props: { modelValue: "one", options } });
    const second = mount(SelectBox, { props: { modelValue: "one", options } });
    const firstTrigger = first.find("button");
    const secondTrigger = second.find("button");

    expect(firstTrigger.classes()).toContain("control");
    expect(firstTrigger.attributes("id")).toBeTruthy();
    expect(secondTrigger.attributes("id")).toBeTruthy();
    expect(firstTrigger.attributes("id")).not.toBe(secondTrigger.attributes("id"));

    const firstTriggerId = firstTrigger.attributes("id");
    await firstTrigger.trigger("click");
    const firstList = first.find('[role="listbox"]');

    expect(firstTrigger.attributes("id")).toBe(firstTriggerId);
    expect(firstList.attributes("id")).toBeTruthy();
    expect(firstList.attributes("id")).not.toBe(secondTrigger.attributes("id"));
    expect(firstTrigger.attributes("aria-controls")).toBe(firstList.attributes("id"));
    expect(firstList.attributes("aria-labelledby")).toBe(firstTriggerId);

    await firstTrigger.trigger("click");
    expect(firstTrigger.attributes("aria-controls")).toBeUndefined();
  });

  it("schließt bei ESC auf dem trigger nur die liste, ohne das event weiterzugeben", async () => {
    const parentKeydowns: string[] = [];
    const wrapper = mount(
      {
        components: { SelectBox },
        data: () => ({ options }),
        methods: {
          onKeydown(e: KeyboardEvent) {
            parentKeydowns.push(e.key);
          },
        },
        template:
          '<div @keydown="onKeydown"><SelectBox model-value="one" :options="options" /></div>',
      },
      { attachTo: document.body },
    );
    const trigger = wrapper.find("button");
    await trigger.trigger("click");
    expect(wrapper.find('[role="listbox"]').exists()).toBe(true);

    await trigger.trigger("keydown", { key: "Escape" });

    expect(wrapper.find('[role="listbox"]').exists()).toBe(false);
    expect(parentKeydowns).toEqual([]);
    wrapper.unmount();
  });

  it("behält eine übergebene trigger-id", () => {
    const wrapper = mount(SelectBox, {
      props: { id: "compat-tool", modelValue: "one", options },
    });

    expect(wrapper.find("button").attributes("id")).toBe("compat-tool");
  });

  it("schließt bei Tab auf dem trigger, ohne den default zu verhindern", async () => {
    const wrapper = mount(SelectBox, { props: { modelValue: "one", options } });
    const trigger = wrapper.find("button");
    await trigger.trigger("click");

    const event = tabEvent(false, true);
    trigger.element.dispatchEvent(event);
    await wrapper.vm.$nextTick();

    expect(event.defaultPrevented).toBe(false);
    expect(wrapper.find('[role="listbox"]').exists()).toBe(false);
  });

  it("schließt bei Tab und Shift+Tab auf einer option, ohne den default zu verhindern", async () => {
    for (const shiftKey of [false, true]) {
      const wrapper = mount(SelectBox, { props: { modelValue: "one", options } });
      await wrapper.find("button").trigger("click");
      const option = wrapper.find('[role="option"]');
      const event = tabEvent(shiftKey, true);

      option.element.dispatchEvent(event);
      await wrapper.vm.$nextTick();

      expect(event.defaultPrevented).toBe(false);
      expect(wrapper.find('[role="listbox"]').exists()).toBe(false);
      wrapper.unmount();
    }
  });

  it("gibt bei Tab und Shift+Tab auf einer option den fokus an den trigger zurück", async () => {
    for (const shiftKey of [false, true]) {
      const wrapper = mount(SelectBox, {
        props: { modelValue: "one", options },
        attachTo: document.body,
      });
      const trigger = wrapper.find("button");
      await trigger.trigger("click");

      const option = wrapper.find('[role="option"]');
      const optionElement = option.element;
      if (!(optionElement instanceof HTMLElement)) throw new Error("option ist kein HTMLElement");
      optionElement.focus();
      expect(document.activeElement).toBe(optionElement);

      const event = tabEvent(shiftKey, true);
      optionElement.dispatchEvent(event);
      await nextTick();
      await nextTick();

      expect(event.defaultPrevented).toBe(false);
      expect(wrapper.find('[role="listbox"]').exists()).toBe(false);
      expect(document.activeElement).toBe(trigger.element);

      wrapper.unmount();
      document.body.innerHTML = "";
    }
  });

  it("öffnet beim klick und bei ArrowDown am ausgewählten index statt immer bei 0", async () => {
    const threeOptions = [
      { value: "one", label: "One" },
      { value: "two", label: "Two" },
      { value: "three", label: "Three" },
    ];
    const wrapper = mount(SelectBox, {
      props: { modelValue: "two", options: threeOptions },
      attachTo: document.body,
    });

    await wrapper.find("button").trigger("click");
    let items = wrapper.findAll('[role="option"]');
    expect(items[1]?.classes()).toContain("hl");

    await wrapper.find("button").trigger("keydown", { key: "Escape" });
    await wrapper.find("button").trigger("keydown", { key: "ArrowDown" });
    await nextTick();
    items = wrapper.findAll('[role="option"]');
    expect(items[1]?.classes()).toContain("hl");
    expect(document.activeElement).toBe(items[1]?.element);

    wrapper.unmount();
  });

  it("unterstützt Home und End in der geöffneten Liste", async () => {
    const threeOptions = [
      { value: "one", label: "One" },
      { value: "two", label: "Two" },
      { value: "three", label: "Three" },
    ];
    const wrapper = mount(SelectBox, {
      props: { modelValue: "two", options: threeOptions },
      attachTo: document.body,
    });

    await wrapper.find("button").trigger("click");
    const list = wrapper.get('[role="listbox"]');
    await list.trigger("keydown", { key: "End" });
    await nextTick();
    let items = wrapper.findAll('[role="option"]');
    expect(items[2]?.classes()).toContain("hl");
    expect(document.activeElement).toBe(items[2]?.element);

    await list.trigger("keydown", { key: "Home" });
    await nextTick();
    items = wrapper.findAll('[role="option"]');
    expect(items[0]?.classes()).toContain("hl");
    expect(document.activeElement).toBe(items[0]?.element);

    wrapper.unmount();
  });

  it("bleibt bei leerer options-liste ohne negative indizes stabil", async () => {
    const wrapper = mount(SelectBox, {
      props: { modelValue: "", options: [] },
      attachTo: document.body,
    });
    const trigger = wrapper.get("button");
    await trigger.trigger("keydown", { key: "ArrowUp" });
    await nextTick();
    const list = wrapper.get('[role="listbox"]');
    await list.trigger("keydown", { key: "ArrowDown" });
    await list.trigger("keydown", { key: "ArrowUp" });
    await list.trigger("keydown", { key: "Home" });
    await list.trigger("keydown", { key: "End" });
    await list.trigger("keydown", { key: "Enter" });
    expect(wrapper.emitted("update:modelValue")).toBeUndefined();
    expect(wrapper.findAll('[role="option"]')).toHaveLength(0);

    wrapper.unmount();
  });
});
