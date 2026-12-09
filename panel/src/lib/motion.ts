import { createEffect, createRoot, createSignal, type Accessor } from "solid-js";

const query =
  typeof window === "undefined" ? null : window.matchMedia("(prefers-reduced-motion: reduce)");
const [osReduced, setOsReduced] = createSignal(query?.matches ?? false);
query?.addEventListener("change", (ev) => {
  setOsReduced(ev.matches);
});

/** Motion paused from the panel itself (the ⌘K palette), for this page view. */
const [paused, setPaused] = createSignal(false);

/**
 * Whether motion is off: the viewer asked the system for less of it, or
 * paused it in the panel. Everything that animates from script checks it, and
 * the `motion-off` class on the root turns the CSS motion off too.
 */
export const reducedMotion: Accessor<boolean> = () => osReduced() || paused();

/** Motion paused from the panel; the system setting is separate. */
export const motionPaused: Accessor<boolean> = paused;
export const setMotionPaused = (value: boolean): void => {
  setPaused(value);
};

if (typeof document !== "undefined") {
  createRoot(() => {
    createEffect(() => {
      document.documentElement.classList.toggle("motion-off", paused());
    });
  });
}
