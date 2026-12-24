import { nextTick, onBeforeUnmount, onMounted, type Ref } from "vue";
import { focusFirstFocusable, restoreFocus, trapFocus } from "../a11y";
import { useUiStore } from "../stores/uiStore";

export interface ModalDialogOptions {
  onClose: () => void;
  trackModal?: boolean;
}

export function useModalDialog(dialogRef: Ref<HTMLElement | null>, options: ModalDialogOptions) {
  const ui = options.trackModal ? useUiStore() : null;
  let lastFocusedElement: HTMLElement | null = null;
  let unmounted = false;

  async function focusDialog(): Promise<void> {
    await nextTick();
    if (!unmounted) focusFirstFocusable(dialogRef.value);
  }

  function onKeydown(event: KeyboardEvent) {
    if (event.key === "Escape") {
      event.preventDefault();
      event.stopPropagation();
      options.onClose();
      return;
    }
    trapFocus(event, dialogRef.value);
  }

  onMounted(async () => {
    lastFocusedElement =
      document.activeElement instanceof HTMLElement ? document.activeElement : null;
    ui?.openModal();
    await focusDialog();
  });

  onBeforeUnmount(() => {
    unmounted = true;
    ui?.closeModal();
    restoreFocus(lastFocusedElement);
  });

  return { onKeydown, focusDialog };
}
