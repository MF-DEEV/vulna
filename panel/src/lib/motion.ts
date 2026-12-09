import { createSignal, type Accessor } from "solid-js";

const query =
  typeof window === "undefined" ? null : window.matchMedia("(prefers-reduced-motion: reduce)");
const [reduced, setReduced] = createSignal(query?.matches ?? false);
query?.addEventListener("change", (ev) => {
  setReduced(ev.matches);
});

/**
 * Whether the viewer asked for less motion. Tracks changes to the setting.
 * Everything that animates from script checks it; CSS turns its own motion off.
 */
export const reducedMotion: Accessor<boolean> = reduced;
