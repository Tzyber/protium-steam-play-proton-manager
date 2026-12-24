const FOCUSABLE_SELECTOR = [
  "a[href]",
  "button:not([disabled])",
  'input:not([disabled]):not([type="hidden"])',
  "select:not([disabled])",
  "textarea:not([disabled])",
  '[tabindex]:not([tabindex="-1"])',
].join(",");

function getFocusableElements(root: HTMLElement): HTMLElement[] {
  return Array.from(root.querySelectorAll<HTMLElement>(FOCUSABLE_SELECTOR)).filter((el) => {
    if (el.hasAttribute("disabled")) return false;
    if (el.getAttribute("aria-hidden") === "true") return false;
    // der selector ist eine union: <button tabindex="-1"> matcht über den
    // button-zweig, obwohl es aus der tab-reihenfolge entfernt wurde. ein
    // focus-trap darf solche elemente nicht anspringen.
    if (el.tabIndex < 0) return false;
    return true;
  });
}

export function focusFirstFocusable(root: HTMLElement | null): boolean {
  if (!root) return false;
  const [first] = getFocusableElements(root);
  const target = first ?? root;
  target.focus({ preventScroll: true });
  return true;
}

export function trapFocus(event: KeyboardEvent, root: HTMLElement | null): void {
  if (event.key !== "Tab" || !root) return;

  const focusable = getFocusableElements(root);
  if (!focusable.length) {
    event.preventDefault();
    root.focus({ preventScroll: true });
    return;
  }

  const current = document.activeElement;
  // focusable ist garantiert nicht leer (guard oben), ?? root macht TS happy
  const first = focusable[0] ?? root;
  const last = focusable[focusable.length - 1] ?? root;

  // shift+tab fängt am ersten element und springt zum letzten, tab umgekehrt.
  const [edge, wrap] = event.shiftKey ? [first, last] : [last, first];
  if (current === edge || !root.contains(current)) {
    event.preventDefault();
    wrap.focus({ preventScroll: true });
  }
}

export function restoreFocus(target: HTMLElement | null): void {
  // nach unmount: aktiver sidebar-tab → view-h1 → body
  const next =
    (target?.isConnected ? target : null) ??
    document.querySelector<HTMLElement>('[aria-current="page"]') ??
    document.querySelector<HTMLElement>(".content h1") ??
    document.body;
  next.focus({ preventScroll: true });
}

export function nextTabIndex(key: string, index: number, count: number): number | null {
  if (count <= 0) return null;
  if (key === "ArrowRight") return (index + 1) % count;
  if (key === "ArrowLeft") return (index - 1 + count) % count;
  if (key === "Home") return 0;
  if (key === "End") return count - 1;
  return null;
}
