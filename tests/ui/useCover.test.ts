// @vitest-environment happy-dom
import { mount } from "@vue/test-utils";
import { describe, expect, it, vi } from "vitest";
import { nextTick, ref } from "vue";
import type { Game } from "../../src/core/types";

const { mockReadFile } = vi.hoisted(() => ({
  mockReadFile: vi.fn<(path: string) => Promise<Uint8Array>>(),
}));

vi.mock("../../src/core/adapters/tauri", async () => {
  const { fakePorts } = await import("../support/fakePorts");
  return { tauriPorts: fakePorts({ fs: { readFile: mockReadFile } }) };
});

import { useCover } from "../../src/ui/composables/useCover";
import { game as makeGame } from "../support/factories";

function game(appId: number, localHeader: string | null): Game {
  return makeGame({
    appId,
    library: "/library",
    sizeBytes: 0,
    localHeader,
    headerImage: `https://cdn.example/${appId}.jpg`,
  });
}

describe("useCover", () => {
  it("zeigt ohne lokales cover nach einem cdn-fehler den platzhalter", async () => {
    const current = ref<Game | null>(game(7, null));
    let exposed: ReturnType<typeof useCover> | undefined;
    const host = mount({
      setup() {
        exposed = useCover(() => current.value);
        return {};
      },
      template: "<div />",
    });
    if (!exposed) throw new Error("useCover not mounted");
    const cover = exposed;

    await vi.waitFor(() => expect(cover.src.value).toBe("https://cdn.example/7.jpg"));
    cover.onError();
    expect(cover.src.value).toBeNull();

    host.unmount();
  });

  it("lädt lokale cover-bytes als blob-url und fällt danach auf cdn zurück", async () => {
    const create = vi.spyOn(URL, "createObjectURL").mockReturnValue("blob:cover-1");
    const revoke = vi.spyOn(URL, "revokeObjectURL").mockImplementation(() => {});
    mockReadFile.mockResolvedValue(new Uint8Array([1, 2, 3]));
    const current = ref<Game | null>(game(42, "/library/cache/library_header.jpg"));
    let exposed: ReturnType<typeof useCover> | undefined;
    const host = mount({
      setup() {
        exposed = useCover(() => current.value);
        return {};
      },
      template: "<div />",
    });
    if (!exposed) throw new Error("useCover not mounted");
    const cover = exposed;

    await nextTick();
    await vi.waitFor(() => expect(cover.src.value).toBe("blob:cover-1"));
    expect(mockReadFile).toHaveBeenCalledWith("/library/cache/library_header.jpg");

    cover.onError();
    expect(cover.src.value).toBe("https://cdn.example/42.jpg");
    expect(revoke).toHaveBeenCalledWith("blob:cover-1");
    cover.onError();
    expect(cover.src.value).toBeNull();

    host.unmount();
    create.mockRestore();
    revoke.mockRestore();
  });

  it("widerruft alte blob-url bei spielwechsel und verwirft verspätete antworten", async () => {
    const revoke = vi.spyOn(URL, "revokeObjectURL").mockImplementation(() => {});
    const deferred: { resolve: (bytes: Uint8Array) => void } = { resolve: () => {} };
    mockReadFile.mockImplementation(
      (path) =>
        new Promise<Uint8Array>((resolve) => {
          if (path.endsWith("one.jpg")) deferred.resolve = resolve;
          else resolve(new Uint8Array([9]));
        }),
    );
    const current = ref<Game | null>(game(1, "/library/one.jpg"));
    let exposed: ReturnType<typeof useCover> | undefined;
    const host = mount({
      setup() {
        exposed = useCover(() => current.value);
        return {};
      },
      template: "<div />",
    });
    if (!exposed) throw new Error("useCover not mounted");
    const cover = exposed;
    await nextTick();

    current.value = game(2, "/library/two.jpg");
    await nextTick();
    await vi.waitFor(() => expect(mockReadFile).toHaveBeenCalledWith("/library/two.jpg"));
    await vi.waitFor(() => expect(cover.src.value).toContain("blob:"));
    deferred.resolve(new Uint8Array([9]));
    await nextTick();

    expect(cover.src.value).not.toContain("one.jpg");
    expect(cover.src.value).toContain("blob:");

    host.unmount();
    revoke.mockRestore();
  });

  it("widerruft blob-url beim unmount", async () => {
    const revoke = vi.spyOn(URL, "revokeObjectURL").mockImplementation(() => {});
    const create = vi.spyOn(URL, "createObjectURL").mockReturnValue("blob:cover-unmount");
    mockReadFile.mockResolvedValue(new Uint8Array([4]));
    const current = ref<Game | null>(game(7, "/library/seven.jpg"));
    let exposed: ReturnType<typeof useCover> | undefined;
    const host = mount({
      setup() {
        exposed = useCover(() => current.value);
        return {};
      },
      template: "<div />",
    });
    if (!exposed) throw new Error("useCover not mounted");
    const cover = exposed;

    await vi.waitFor(() => expect(cover.src.value).toBe("blob:cover-unmount"));
    host.unmount();
    expect(revoke).toHaveBeenCalledWith("blob:cover-unmount");

    create.mockRestore();
    revoke.mockRestore();
  });

  it("wartet mit rootEl bis IntersectionObserver schneidet und trennt danach", async () => {
    mockReadFile.mockClear();
    const create = vi.spyOn(URL, "createObjectURL").mockReturnValue("blob:cover-lazy");
    const revoke = vi.spyOn(URL, "revokeObjectURL").mockImplementation(() => {});
    mockReadFile.mockResolvedValue(new Uint8Array([7]));

    let observerCb: IntersectionObserverCallback | undefined;
    const observe = vi.fn();
    const disconnect = vi.fn();
    const ctorArgs: IntersectionObserverInit[] = [];
    const OriginalIO = globalThis.IntersectionObserver;
    class FakeObserver {
      constructor(cb: IntersectionObserverCallback, init?: IntersectionObserverInit) {
        observerCb = cb;
        if (init) ctorArgs.push(init);
      }
      observe = observe;
      disconnect = disconnect;
      unobserve = vi.fn();
      takeRecords = vi.fn(() => []);
      root = null;
      rootMargin = "";
      thresholds = [];
    }
    vi.stubGlobal("IntersectionObserver", FakeObserver);

    try {
      const current = ref<Game | null>(game(88, "/library/88.jpg"));
      let exposed: ReturnType<typeof useCover> | undefined;
      const host = mount({
        setup() {
          const rootEl = ref<HTMLElement | null>(null);
          exposed = useCover(() => current.value, rootEl);
          return { rootEl };
        },
        template: '<div ref="rootEl" />',
      });
      await nextTick();
      if (!exposed) throw new Error("useCover not mounted");

      expect(ctorArgs[0]?.rootMargin).toBe("200px");
      expect(observe).toHaveBeenCalledTimes(1);
      expect(mockReadFile).not.toHaveBeenCalled();
      expect(exposed.src.value).toBeNull();

      observerCb?.(
        [{ isIntersecting: true } as IntersectionObserverEntry],
        {} as IntersectionObserver,
      );
      await vi.waitFor(() => expect(exposed?.src.value).toBe("blob:cover-lazy"));
      expect(mockReadFile).toHaveBeenCalledWith("/library/88.jpg");
      expect(disconnect).toHaveBeenCalled();

      host.unmount();
    } finally {
      vi.stubGlobal("IntersectionObserver", OriginalIO);
      create.mockRestore();
      revoke.mockRestore();
    }
  });

  it("lädt bei neuem Spielobjekt mit gleichen Cover-Feldern nicht neu", async () => {
    mockReadFile.mockClear();
    const create = vi.spyOn(URL, "createObjectURL").mockReturnValue("blob:cover-stable");
    const revoke = vi.spyOn(URL, "revokeObjectURL").mockImplementation(() => {});
    mockReadFile.mockResolvedValue(new Uint8Array([5]));

    const current = ref<Game | null>(game(77, "/library/77.jpg"));
    let exposed: ReturnType<typeof useCover> | undefined;
    const host = mount({
      setup() {
        exposed = useCover(() => current.value);
        return {};
      },
      template: "<div />",
    });
    if (!exposed) throw new Error("useCover not mounted");

    await vi.waitFor(() => expect(exposed?.src.value).toBe("blob:cover-stable"));
    expect(mockReadFile).toHaveBeenCalledTimes(1);

    current.value = { ...game(77, "/library/77.jpg"), name: "Neuer Name nach Rescan" };
    await nextTick();
    await Promise.resolve();
    await Promise.resolve();

    expect(mockReadFile).toHaveBeenCalledTimes(1);
    expect(revoke).not.toHaveBeenCalled();

    host.unmount();
    create.mockRestore();
    revoke.mockRestore();
  });
});
