/**
 * Moves focus to the first control of a rack module. The module's card appears
 * when the WebSocket echo arrives, so this retries for a moment.
 */
export function focusModule(id: string, attempt = 0): void {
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
