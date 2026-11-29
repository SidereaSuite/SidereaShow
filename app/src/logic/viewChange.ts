// The window's side of a view change (Auto, Linked, channel, Debayer): the controls follow the click at once, the changes reach the
// backend one after the other in the order they were made, and only the answer of the newest change for the image still on screen is
// applied. The window state is injected, so the rules are testable without Tauri (state.ts wires it up).

import type { PatternName, ViewStateDto } from "../types";
import { createLatest, createSerial } from "./latest";

/** What a Debayer click looks like before the backend has answered: a pick sets the pattern, and without a pattern nothing can be on. */
export function optimisticDebayer(view: ViewStateDto, enabled: boolean, pattern?: PatternName): void {
  if (pattern) view.debayer.pattern = pattern;
  view.debayer.enabled = enabled && view.debayer.pattern !== null;
}

export interface ViewControlWindow {
  /** The view state of the document on screen, `null` without one. */
  current(): ViewStateDto | null;
  /** Takes an answer that belongs to the document on screen. */
  apply(view: ViewStateDto): void;
  /** A change failed for a reason the user should see. */
  fail(message: string): void;
  /** The state as the backend has it, to find back after a failure. */
  reread(): Promise<ViewStateDto | null>;
  /** The text of a rejection. */
  errorText(error: unknown): string;
  /** The rejection of a change that a newer one overtook. */
  superseded: string;
}

export interface ViewControl {
  change(optimistic: (view: ViewStateDto) => void, call: () => Promise<ViewStateDto>): Promise<void>;
}

export function createViewControl(window: ViewControlWindow): ViewControl {
  const newest = createLatest();
  const inOrder = createSerial();

  // The answer of a change for an image that has been replaced meanwhile must not touch the new document: it carries the image id.
  const accept = (token: number, view: ViewStateDto): void => {
    if (newest.isCurrent(token) && window.current()?.imageId === view.imageId) window.apply(view);
  };

  return {
    change(optimistic, call) {
      const shown = window.current();
      if (!shown) return Promise.resolve();
      const token = newest.next();
      optimistic(shown);
      return inOrder(async () => {
        try {
          accept(token, await call());
        } catch (error) {
          const message = window.errorText(error);
          if (!newest.isCurrent(token) || message === window.superseded) return;
          window.fail(message);
          const view = await window.reread().catch(() => null);
          if (view) accept(token, view);
        }
      });
    },
  };
}
