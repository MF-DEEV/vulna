// The opening. Specks scattered over a dark screen fly together into the
// logo's sphere and ring while the word "vulna" draws itself beside it. Then
// the logo, now the real SVG, flies up into the navigation, and the particles
// it was made of stream off to the right and build the hero's recording,
// which takes over once they have settled.
//
// It plays in full once a session (about 2.5 s; a key, a click or the wheel
// skips it), and as a short build of the recording on later visits. None of
// it plays under prefers-reduced-motion.

import lockupSvg from "../../../docs/brand/vulna-logo.svg" with { type: "text" };

import type { Frame, Placement } from "./engine.ts";
import { IDENTITY, rotation } from "./engine.ts";
import type { Scene } from "./director.ts";
import { LOGO, logoBox, ringAxis } from "./shapes.ts";

const SEEN = "vulna-intro";

const ease = (t: number) => (t < 0.5 ? 4 * t * t * t : 1 - (-2 * t + 2) ** 3 / 2);
const clamp = (t: number) => Math.min(1, Math.max(0, t));

function seen(): boolean {
  try {
    return sessionStorage.getItem(SEEN) === "1";
  } catch {
    return false;
  }
}

function remember(): void {
  try {
    sessionStorage.setItem(SEEN, "1");
  } catch {
    // Private windows may refuse; the opening then plays again next time.
  }
}

/** Keeps the hero's recording from loading and playing while nobody can see it. */
function holdCover(scene: Scene): void {
  const cover = scene.covers[0];
  if (!cover) return;
  cover.style.opacity = "0";
  cover.setAttribute("data-dormant", "");
  cover.dispatchEvent(new Event("clip:refresh"));
}

/** Shows the hero's recording, fading it in over the settled mosaic, and lets it play. */
function revealCovers(scene: Scene): void {
  const cover = scene.covers[0];
  if (!cover) return;
  cover.removeAttribute("data-dormant");
  cover.dispatchEvent(new Event("clip:refresh"));
  cover.animate([{ opacity: 0 }, { opacity: 1 }], { duration: 420, easing: "ease-out" });
}

/** The short version: the specks build the recording, nothing else moves. */
function shortIntro(scene: Scene): void {
  const start = performance.now() / 1000;
  const from = scene.scatter(0.5);
  let shown = false;
  scene.takeOver((time) => {
    const k = clamp((time - start) / 0.9);
    if (k > 0.78 && !shown) {
      shown = true;
      revealCovers(scene);
    }
    if (k >= 1) return null;
    return {
      from,
      to: scene.shape("top"),
      fromAt: scene.viewport(),
      toAt: scene.placement("top", time),
      progress: ease(k),
      swirl: 40,
    };
  });
}

export async function playIntro(
  scene: Scene,
  stopScroll: () => void,
  startScroll: () => void,
): Promise<void> {
  const html = document.documentElement;
  const root = document.querySelector<HTMLElement>("[data-intro]");
  const reduced = matchMedia("(prefers-reduced-motion: reduce)").matches;
  if (reduced) {
    html.classList.remove("is-intro");
    return;
  }
  // From here the hero's recording waits for the particles to build it.
  holdCover(scene);
  const bail = () => {
    html.classList.remove("is-intro");
    revealCovers(scene);
    startScroll();
  };
  if (!root || !html.classList.contains("is-intro") || seen()) {
    html.classList.remove("is-intro");
    await Promise.race([scene.ready, new Promise((r) => setTimeout(r, 1200))]);
    shortIntro(scene);
    return;
  }
  remember();
  stopScroll();

  const veil = root.querySelector<HTMLElement>(".intro-veil");
  const holder = root.querySelector<HTMLElement>(".intro-lockup");
  const navLogo = document.querySelector<HTMLElement>(".brand .logo");
  if (!veil || !holder || !navLogo) {
    bail();
    return;
  }
  holder.innerHTML = lockupSvg.replace(/<title>[^<]*<\/title>/, "");
  const svg = holder.querySelector("svg");
  const mark = svg?.querySelector(":scope > g");
  const word = svg?.querySelector<SVGPathElement>("path");
  if (!svg || !mark || !word) {
    bail();
    return;
  }
  svg.setAttribute("aria-hidden", "true");
  mark.setAttribute("opacity", "0");

  // The wordmark draws itself through a mask that a solid copy of its outline reveals.
  const ns = "http://www.w3.org/2000/svg";
  const mask = document.createElementNS(ns, "mask");
  mask.id = "intro-draw";
  mask.setAttribute("maskUnits", "userSpaceOnUse");
  for (const [k, v] of [
    ["x", "-2000"],
    ["y", "-2000"],
    ["width", "6000"],
    ["height", "6000"],
  ]) {
    mask.setAttribute(k ?? "", v ?? "");
  }
  const pen = word.cloneNode() as SVGPathElement;
  const length = word.getTotalLength();
  pen.setAttribute("stroke", "#fff");
  pen.removeAttribute("stroke-dasharray");
  pen.setAttribute("stroke-width", String(Number(word.getAttribute("stroke-width") ?? 6) * 2.4));
  pen.style.strokeDasharray = `${String(length)} ${String(length)}`;
  pen.style.strokeDashoffset = String(length);
  mask.append(pen);
  word.parentElement?.insertBefore(mask, word);
  word.setAttribute("mask", "url(#intro-draw)");

  await Promise.race([scene.ready, new Promise((r) => setTimeout(r, 1500))]);

  // Where the logo's sphere sits on screen, so the particles land on the SVG's dots.
  const box = logoBox();
  const r = mark.getBoundingClientRect();
  const k = r.width / (box.x1 - box.x0);
  const logoAt = (spin: number, alpha = 1): Placement => ({
    x: r.left + (LOGO.cx - box.x0) * k,
    y: r.top + (LOGO.cy - box.y0) * k,
    scale: LOGO.unit * k,
    rot: spin === 0 ? IDENTITY : rotation(axis, spin),
    alpha,
  });
  const axis = ringAxis();
  const scatter = scene.scatter(0.8);
  const start = performance.now() / 1000;
  let phase = 0;
  let done = false;

  const finish = () => {
    if (done) return;
    done = true;
    if (phase < 4) revealCovers(scene);
    scene.takeOver(null);
    html.classList.remove("is-intro");
    root.remove();
    for (const ev of ["keydown", "pointerdown", "wheel", "touchstart"])
      removeEventListener(ev, finish);
    startScroll();
  };
  for (const ev of ["keydown", "pointerdown", "wheel", "touchstart"]) {
    addEventListener(ev, finish, { passive: true });
  }

  scene.takeOver((time): Frame | null => {
    if (done) return null;
    const t = time - start;
    if (t < 1.5) {
      const p = ease(clamp(t / 1.2));
      if (phase === 0 && t > 0.7) {
        phase = 1;
        pen.animate([{ strokeDashoffset: String(length) }, { strokeDashoffset: "0" }], {
          duration: 700,
          easing: "cubic-bezier(0.65, 0, 0.35, 1)",
          fill: "forwards",
        });
      }
      if (phase === 1 && t > 1.3) {
        phase = 2;
        mark.animate([{ opacity: 0 }, { opacity: 1 }], { duration: 160, fill: "forwards" });
      }
      return {
        from: scatter,
        to: scene.saturn,
        fromAt: scene.viewport(),
        toAt: logoAt(-1.3 * (1 - p) ** 2),
        progress: p,
        swirl: 90,
      };
    }
    if (phase < 3) {
      phase = 3;
      // The logo flies into the navigation while the veil lifts.
      const from = svg.getBoundingClientRect();
      const to = navLogo.getBoundingClientRect();
      const s = to.height / from.height;
      veil.animate([{ opacity: 1 }, { opacity: 0 }], {
        duration: 520,
        easing: "ease-out",
        fill: "forwards",
      });
      const flight = holder.animate(
        [
          { transform: "translate(0, 0) scale(1)" },
          {
            transform: `translate(${String(to.left - from.left)}px, ${String(to.top - from.top)}px) scale(${String(s)})`,
          },
        ],
        { duration: 780, easing: "cubic-bezier(0.65, 0, 0.35, 1)", fill: "forwards" },
      );
      void flight.finished.then(() => {
        html.classList.add("intro-landed");
        holder.animate([{ opacity: 1 }, { opacity: 0 }], { duration: 200, fill: "forwards" });
      });
    }
    const p = clamp((t - 1.5) / 1.05);
    if (phase === 3 && p > 0.8) {
      phase = 4;
      revealCovers(scene);
    }
    if (p >= 1) {
      finish();
      return null;
    }
    return {
      from: scene.saturn,
      to: scene.shape("top"),
      fromAt: logoAt(0),
      toAt: scene.placement("top", time),
      progress: ease(p),
      swirl: 70,
    };
  });
}
