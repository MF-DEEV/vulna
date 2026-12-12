import { mountChart } from "./chart.ts";
import { mountClips } from "./clips.ts";
import data from "./data/session.json";
import { mountMotion } from "./motion.ts";
import { mountScene } from "./particles/director.ts";
import { playIntro } from "./particles/intro.ts";
import { mountScroll } from "./scroll.ts";
import { type StoredSession, decode } from "./session.ts";
import { mountShowcase } from "./showcase.ts";
import { mountTabs } from "./tabs.ts";

function need(selector: string): HTMLElement {
  const el = document.querySelector<HTMLElement>(selector);
  if (!el) throw new Error(`missing ${selector}`);
  return el;
}

const scroller = mountScroll();
// If the particles give up (no WebGL, or too slow), scrolling never stays stopped.
document.addEventListener("scene:still", () => {
  scroller.start();
});
const scene = mountScene(document.body);
if (scene) {
  void playIntro(
    scene,
    () => {
      scroller.stop();
    },
    () => {
      scroller.start();
    },
  );
} else {
  document.documentElement.classList.remove("is-intro");
}

mountChart(decode(data as unknown as StoredSession), {
  canvas: need(".chart-canvas") as HTMLCanvasElement,
  toggle: need("[data-chart-toggle]") as HTMLButtonElement,
  rate: need('[data-readout="rate"]'),
  broken: need('[data-readout="broken"]'),
  p95: need('[data-readout="p95"]'),
  phase: need('[data-readout="phase"]'),
  announcer: need("[data-chart-announcer]"),
});
mountTabs();
mountShowcase();
mountClips();
mountMotion();

// Copy buttons hold all three of their labels and show one, so the button
// keeps its size whatever it says. When the clipboard says no, the command is
// selected instead, ready for the keyboard.
for (const button of document.querySelectorAll<HTMLButtonElement>("[data-copy]")) {
  const source = document.getElementById(button.dataset["copy"] ?? "");
  const status = button.parentElement?.querySelector("[data-copy-status]");
  let reset = 0;
  const show = (state: "idle" | "done" | "failed", said: string) => {
    button.dataset["state"] = state;
    if (status) status.textContent = said;
    clearTimeout(reset);
    if (state !== "idle") {
      reset = window.setTimeout(() => {
        show("idle", "");
      }, 2000);
    }
  };
  button.addEventListener("click", () => {
    const text = source?.textContent ?? "";
    navigator.clipboard.writeText(text).then(
      () => {
        show("done", "Copied");
      },
      () => {
        if (source) getSelection()?.selectAllChildren(source);
        show("failed", "Couldn't copy, so the command is selected. Copy it with the keyboard.");
      },
    );
  });
}

// Boxes that scroll sideways become keyboard stops with a name, but only
// while they actually overflow.
const scrollers = new ResizeObserver((entries) => {
  for (const { target } of entries) {
    const overflows = target.scrollWidth > target.clientWidth + 1;
    if (overflows) {
      target.setAttribute("tabindex", "0");
      target.setAttribute("role", "region");
      target.setAttribute("aria-label", (target as HTMLElement).dataset["scrollLabel"] ?? "");
    } else {
      for (const name of ["tabindex", "role", "aria-label"]) target.removeAttribute(name);
    }
  }
});
for (const el of document.querySelectorAll("[data-scroll-label]")) scrollers.observe(el);

// A table that scrolls sideways fades at its right edge while there is more
// of it to the right.
for (const wrap of document.querySelectorAll<HTMLElement>(".table-wrap")) {
  const box = wrap.querySelector<HTMLElement>(".table-scroll");
  if (!box) continue;
  const check = () => {
    wrap.dataset["more"] = String(box.scrollLeft + box.clientWidth < box.scrollWidth - 2);
  };
  box.addEventListener("scroll", check, { passive: true });
  new ResizeObserver(check).observe(box);
}

// The comparison shows its five main rows; the button shows the rest. Without
// this script every row shows.
const table = document.querySelector<HTMLElement>("[data-compare]");
const moreRows = document.querySelector<HTMLButtonElement>("[data-more-rows]");
if (table && moreRows) {
  const label = moreRows.querySelector("span");
  const extra = [...table.querySelectorAll<HTMLElement>("tr.extra")];
  const set = (open: boolean) => {
    for (const row of extra) row.hidden = !open;
    moreRows.setAttribute("aria-expanded", String(open));
    if (label) label.textContent = open ? "Show fewer rows" : "Show three more rows";
  };
  moreRows.hidden = false;
  set(false);
  moreRows.addEventListener("click", () => {
    set(moreRows.getAttribute("aria-expanded") !== "true");
  });
}
