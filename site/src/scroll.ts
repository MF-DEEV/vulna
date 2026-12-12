// Smooth scrolling, from Lenis, on the motion library's frame loop so the
// particles read the same scroll position the page is drawn at. Links to a
// section glide there instead of jumping, then put the section's address in
// the URL and move keyboard focus to its heading. Under
// prefers-reduced-motion the wheel scrolls natively and links jump.

import Lenis from "lenis";
import { frame, type FrameData } from "motion";

export interface Scroller {
  stop(): void;
  start(): void;
}

/** Focus lands on the section's heading, or the target itself. */
function focusTarget(target: HTMLElement): void {
  const heading = target.matches("h1, h2, h3")
    ? target
    : (target.querySelector<HTMLElement>("h1, h2") ?? target);
  if (!heading.hasAttribute("tabindex")) heading.setAttribute("tabindex", "-1");
  heading.focus({ preventScroll: true });
}

export function mountScroll(): Scroller {
  const lenis = new Lenis({
    autoRaf: false,
    lerp: 0.11,
    wheelMultiplier: 0.9,
    respectReducedMotion: true,
  });
  frame.update((data: FrameData) => {
    lenis.raf(data.timestamp);
  }, true);

  document.addEventListener("click", (ev) => {
    if (ev.defaultPrevented || ev.button !== 0 || ev.metaKey || ev.ctrlKey || ev.shiftKey) return;
    const link = (ev.target as Element | null)?.closest<HTMLAnchorElement>('a[href^="#"]');
    if (!link) return;
    const hash = link.getAttribute("href") ?? "";
    const target = hash === "#top" ? document.body : document.getElementById(hash.slice(1));
    if (!target) return;
    ev.preventDefault();
    const done = () => {
      history.pushState(null, "", hash);
      focusTarget(hash === "#top" ? (document.getElementById("top") ?? target) : target);
    };
    if (hash === "#top") {
      lenis.scrollTo(0, { duration: 1.3, onComplete: done });
      return;
    }
    // The page's scroll-padding-top already keeps the target clear of the navigation.
    lenis.scrollTo(target, {
      duration: 1.3,
      easing: (t) => (t < 0.5 ? 4 * t * t * t : 1 - (-2 * t + 2) ** 3 / 2),
      onComplete: done,
    });
  });

  return {
    stop() {
      lenis.stop();
    },
    start() {
      lenis.start();
    },
  };
}
