/** Asks the Rack to show a module its filter hides; `detail` is the rule id. */
export const REVEAL_MODULE = "vulna:reveal-module";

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
