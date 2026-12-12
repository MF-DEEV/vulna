// The page's small motion, from the motion library (the one the panel uses):
// the bar under the navigation fills with the page, and the link of the
// section in view lights up. The big motion is the particles' (particles/).

import { scroll } from "motion";

function progressBar(): void {
  const bar = document.querySelector<HTMLElement>(".nav .progress");
  if (!bar) return;
  scroll((progress: number) => {
    bar.style.transform = `scaleX(${progress.toFixed(4)})`;
  });
}

/** The link of the section in view gets .is-active. */
function sectionLinks(): void {
  const links = new Map<Element, HTMLAnchorElement>();
  for (const link of document.querySelectorAll<HTMLAnchorElement>("a[data-spy]")) {
    const section = document.querySelector(link.hash);
    if (section) links.set(section, link);
  }
  const observer = new IntersectionObserver(
    (entries) => {
      for (const entry of entries) {
        links.get(entry.target)?.classList.toggle("is-active", entry.isIntersecting);
      }
    },
    { rootMargin: "-45% 0px -50% 0px" },
  );
  for (const section of links.keys()) observer.observe(section);
}

export function mountMotion(): void {
  sectionLinks();
  progressBar();
}
