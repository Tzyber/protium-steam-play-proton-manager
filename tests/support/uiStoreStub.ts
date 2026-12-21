import { type Mock, vi } from "vitest";

export interface UiStoreStub {
  inertMain: boolean;
  explanationCount: number;
  openExplanation: Mock;
  closeExplanation: Mock;
  showNotification: Mock;
  openGame: Mock;
}

export function createUiStoreStub(overrides: Partial<UiStoreStub> = {}): UiStoreStub {
  return {
    inertMain: false,
    explanationCount: 0,
    openExplanation: vi.fn(),
    closeExplanation: vi.fn(),
    showNotification: vi.fn(),
    openGame: vi.fn(),
    ...overrides,
  };
}
