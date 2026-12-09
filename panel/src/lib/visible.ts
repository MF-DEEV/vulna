import { createSignal, onCleanup, type Accessor } from "solid-js";

/**
 * Whether `el` is on screen in a visible tab. Animations use it to stop
 * drawing while scrolled away, behind another view (display: none counts as
 * off screen) or in a background tab.
 */
export function createVisible(el: () => Element | undefined): Accessor<boolean> {
  const [onScreen, setOnScreen] = createSignal(false);
  const [tabShown, setTabShown] = createSignal(document.visibilityState === "visible");
  const observer = new IntersectionObserver((entries) => {
    for (const entry of entries) setOnScreen(entry.isIntersecting);
  });
  queueMicrotask(() => {
    const target = el();
    if (target) observer.observe(target);
  });
  const onVisibility = () => setTabShown(document.visibilityState === "visible");
  document.addEventListener("visibilitychange", onVisibility);
  onCleanup(() => {
    observer.disconnect();
    document.removeEventListener("visibilitychange", onVisibility);
  });
  return () => onScreen() && tabShown();
}
