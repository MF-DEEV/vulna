/** Asks the Rack to show a module its filter hides; `detail` is the rule id. */
export const REVEAL_MODULE = "vulna:reveal-module";
/** Asks the Device view to show the app on a source; `detail` is `"chromium"` and so on. */
export const SHOW_SOURCE = "vulna:show-source";
/** Asks the Device view to start the device it shows, as its Start button does. */
export const START_DEVICE = "vulna:start-device";
/** Asks the Scenarios view to open a scenario; `detail` is its id. */
export const OPEN_SCENARIO = "vulna:open-scenario";

/** Listens for one of the `vulna:*` requests above until the component goes. */
export function onRequest(name: string, handle: (detail: unknown) => void): () => void {
  const listener = (ev: Event) => {
    handle((ev as CustomEvent<unknown>).detail);
  };
  document.addEventListener(name, listener);
  return () => {
    document.removeEventListener(name, listener);
  };
}

/**
 * Moves focus to the first control of a rack module. The module's card appears
 * when the WebSocket echo arrives, so this retries for a moment.
 */
export function focusModule(id: string, attempt = 0): void {
  if (attempt === 0) document.dispatchEvent(new CustomEvent(REVEAL_MODULE, { detail: id }));
  const target = document
    .getElementById(`${id}-name`)
    ?.closest("article")
    ?.querySelector<HTMLElement>("[tabindex='0'], input:not(:disabled), button:not(:disabled)");
  if (target) {
    target.focus();
    return;
  }
  if (attempt < 30) {
    setTimeout(() => {
      focusModule(id, attempt + 1);
    }, 50);
  }
}

/** Focuses an element by id, e.g. a view's heading after switching views. */
export function focusById(id: string): void {
  requestAnimationFrame(() => {
    document.getElementById(id)?.focus();
  });
}
