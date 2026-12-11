// The page's motion, from the motion library (the one the panel uses): blocks
// rise in as they arrive, the steps' line draws itself with the scroll, the
// report's figures count up, the bar under the navigation fills with the
// page, and the link of the section in view lights up. Nothing here hides
// content until the script runs, and none of it runs under
// prefers-reduced-motion except the section links.
import { animate, inView, scroll, stagger } from "motion";

const EASE = [0.16, 1, 0.3, 1] as const;

/** A number in a report cell, with what comes after it: "2.2 s" is 2.2 and " s". */
export function splitFigure(
  text: string,
): { value: number; decimals: number; unit: string } | null {
  const m = /^(\d+(?:\.(\d+))?)(.*)$/.exec(text.trim());
  if (!m?.[1]) return null;
  return { value: Number(m[1]), decimals: m[2]?.length ?? 0, unit: m[3] ?? "" };
}

function reveals(): void {
  // Only what starts below the fold waits to be scrolled to, so the first
  // screen never blinks, and printing shows everything.
  const below = (el: HTMLElement) => el.getBoundingClientRect().top > innerHeight;
  const hidden: HTMLElement[] = [];
  const hide = (el: HTMLElement) => {
    animate(el, { opacity: 0, y: 18 }, { duration: 0 });
    hidden.push(el);
  };
  for (const el of document.querySelectorAll<HTMLElement>("[data-reveal]")) {
    if (!below(el)) continue;
    hide(el);
    inView(
      el,
      () => {
        animate(el, { opacity: 1, y: 0 }, { duration: 0.7, ease: EASE });
      },
      { amount: 0.15 },
    );
  }
  for (const group of document.querySelectorAll<HTMLElement>("[data-reveal-group]")) {
    if (!below(group)) continue;
    const items = [...group.children] as HTMLElement[];
    items.forEach(hide);
    inView(
      group,
      () => {
        animate(items, { opacity: 1, y: 0 }, { duration: 0.7, ease: EASE, delay: stagger(0.12) });
      },
      { amount: 0.25 },
    );
  }
  addEventListener("beforeprint", () => {
    for (const el of hidden) animate(el, { opacity: 1, y: 0 }, { duration: 0 });
  });
}

function drawSteps(): void {
  const steps = document.querySelector<HTMLElement>(".steps");
  if (!steps) return;
  steps.style.setProperty("--drawn", "0");
  scroll(
    (progress: number) => {
      steps.style.setProperty("--drawn", progress.toFixed(3));
    },
    { target: steps, offset: ["start 85%", "end 55%"] },
  );
}

function countUp(): void {
  for (const el of document.querySelectorAll<HTMLElement>("[data-count]")) {
    const figure = splitFigure(el.textContent);
    if (!figure) continue;
    const { value, decimals, unit } = figure;
    // Hold the cell at its final width, so the row doesn't shift while it counts.
    el.style.minWidth = `${String(el.getBoundingClientRect().width)}px`;
    el.textContent = `${(0).toFixed(decimals)}${unit}`;
    inView(
      el,
      () => {
        animate(0, value, {
          duration: 1.4,
          ease: EASE,
          onUpdate: (v: number) => {
            el.textContent = `${v.toFixed(decimals)}${unit}`;
          },
        });
      },
      { amount: 0.6 },
    );
  }
}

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
  if (matchMedia("(prefers-reduced-motion: reduce)").matches) return;
  reveals();
  drawSteps();
  countUp();
  progressBar();
}
