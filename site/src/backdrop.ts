// The page's moving background, behind everything: an aurora of soft light in
// the panel's colours that drifts, breathes darker and brighter, and shifts
// hue with the section in view; a field of drifting particles with a little
// parallax; and now and then a request streaking across, some of which break
// apart in red-orange or glitch in lime, the way the Monitor shows them. The
// aurora is drawn small and scaled up, since it is all blur anyway. Under
// prefers-reduced-motion it is one still picture.
//
// The aurora follows the canvas aurora on 21st.dev
// (https://21st.dev/@pulkitxm/components/aurora-background): radial blobs on
// sine paths, plus brighter ones blended with "screen".

type Rgb = readonly [number, number, number];

interface Mood {
  colors: readonly [Rgb, Rgb, Rgb];
  /** How bright the aurora is in this section, 0 to 1. */
  light: number;
}

const CYAN: Rgb = [114, 230, 238];
const TEAL: Rgb = [64, 178, 196];
const DEEP: Rgb = [29, 72, 81];
const SKY: Rgb = [79, 150, 214];
const DANGER: Rgb = [255, 109, 88];
const LIME: Rgb = [230, 248, 106];

/** The aurora's colours per section, by the section's id. */
export const MOODS: Record<string, Mood> = {
  top: { colors: [CYAN, TEAL, SKY], light: 1 },
  how: { colors: [TEAL, SKY, DEEP], light: 0.75 },
  modules: { colors: [DANGER, TEAL, DEEP], light: 0.8 },
  panel: { colors: [CYAN, SKY, DEEP], light: 0.85 },
  ci: { colors: [LIME, TEAL, DEEP], light: 0.7 },
  compare: { colors: [TEAL, DEEP, SKY], light: 0.5 },
  start: { colors: [CYAN, TEAL, SKY], light: 1 },
};

/** Moves a colour part of the way towards another. */
export function mix(a: Rgb, b: Rgb, k: number): [number, number, number] {
  return [a[0] + (b[0] - a[0]) * k, a[1] + (b[1] - a[1]) * k, a[2] + (b[2] - a[2]) * k];
}

const rgba = (c: Rgb, a: number) =>
  `rgb(${String(Math.round(c[0]))} ${String(Math.round(c[1]))} ${String(Math.round(c[2]))} / ${a.toFixed(3)})`;

interface Particle {
  x: number;
  y: number;
  z: number;
  drift: number;
  phase: number;
  /** A big, soft light rather than a speck. */
  big: boolean;
}

interface Streak {
  y: number;
  x: number;
  dir: 1 | -1;
  speed: number;
  tail: number;
  kind: "ok" | "broken" | "mutated";
  /** Where a broken one breaks, as a share of the width. */
  at: number;
  /** Time since it broke, in ms. */
  broke: number | null;
}

export function mountBackdrop(root: HTMLElement): void {
  const glow = root.querySelector<HTMLCanvasElement>(".backdrop-glow");
  const dots = root.querySelector<HTMLCanvasElement>(".backdrop-dots");
  const g = glow?.getContext("2d");
  const d = dots?.getContext("2d");
  if (!glow || !dots || !g || !d) return;
  const reduced = matchMedia("(prefers-reduced-motion: reduce)");
  const coarse = matchMedia("(pointer: coarse)");

  let w = 0;
  let h = 0;
  let dpr = 1;
  const GLOW_SCALE = 0.5;
  let particles: Particle[] = [];
  const streaks: Streak[] = [];
  let pointer: { x: number; y: number } | null = null;

  // The section in view sets the mood; the drawn colours ease towards it.
  const sections = [...document.querySelectorAll<HTMLElement>("main > section[id]")];
  let target: Mood = MOODS["top"] ?? { colors: [CYAN, TEAL, SKY], light: 1 };
  const shown: [number, number, number][] = target.colors.map(
    (c) => [...c] as [number, number, number],
  );
  let light = target.light;
  const pickMood = () => {
    const middle = innerHeight / 2;
    for (const section of sections) {
      const r = section.getBoundingClientRect();
      if (r.top <= middle && r.bottom > middle) {
        target = MOODS[section.id] ?? target;
        return;
      }
    }
  };

  const seed = () => {
    const count = Math.min(coarse.matches ? 70 : 170, Math.round((w * h) / 8500));
    particles = Array.from({ length: count }, () => ({
      x: Math.random() * w,
      y: Math.random() * h,
      z: 0.2 + Math.random() * 0.8,
      drift: (Math.random() - 0.5) * 0.012,
      phase: Math.random() * Math.PI * 2,
      big: Math.random() < 0.06,
    }));
  };

  const resize = () => {
    w = innerWidth;
    h = innerHeight;
    dpr = Math.min(1.5, devicePixelRatio || 1);
    glow.width = Math.max(1, Math.round(w * GLOW_SCALE));
    glow.height = Math.max(1, Math.round(h * GLOW_SCALE));
    dots.width = Math.round(w * dpr);
    dots.height = Math.round(h * dpr);
    d.setTransform(dpr, 0, 0, dpr, 0, 0);
    seed();
  };

  let t = 0;

  const drawGlow = () => {
    const gw = glow.width;
    const gh = glow.height;
    const size = Math.max(gw, gh);
    g.clearRect(0, 0, gw, gh);
    // The whole aurora breathes: darker for a while, then back.
    const breath = 0.35 + 0.65 * (0.5 + 0.5 * Math.sin(t * 0.00035));
    const k = light * breath;
    const blobs = 5;
    for (let i = 0; i < blobs; i++) {
      const c = shown[i % 3] ?? CYAN;
      const phase = (i / blobs) * Math.PI * 2 + t * 0.00006;
      const x = gw * 0.5 + Math.sin(phase) * gw * 0.38 + Math.cos(t * 0.00004 + i) * gw * 0.12;
      const y = gh * 0.42 + Math.cos(phase * 0.7) * gh * 0.4 + Math.sin(t * 0.00003 + i) * gh * 0.1;
      const pulse = 0.65 + 0.35 * Math.sin(t * 0.0005 + i * 1.7);
      const grad = g.createRadialGradient(x, y, 0, x, y, size * (0.42 + 0.08 * Math.sin(i)));
      grad.addColorStop(0, rgba(c, 0.3 * k * pulse));
      grad.addColorStop(0.5, rgba(c, 0.1 * k * pulse));
      grad.addColorStop(1, rgba(c, 0));
      g.fillStyle = grad;
      g.fillRect(0, 0, gw, gh);
    }
    g.globalCompositeOperation = "screen";
    for (let i = 0; i < 2; i++) {
      const c = shown[i] ?? CYAN;
      const phase = i * Math.PI + t * 0.00008;
      const x = gw * 0.5 + Math.sin(phase * 1.2) * gw * 0.3;
      const y = gh * 0.3 + Math.cos(phase * 0.9) * gh * 0.25;
      const grad = g.createRadialGradient(x, y, 0, x, y, size * 0.3);
      grad.addColorStop(0, rgba(c, 0.16 * k));
      grad.addColorStop(1, rgba(c, 0));
      g.fillStyle = grad;
      g.fillRect(0, 0, gw, gh);
    }
    g.globalCompositeOperation = "source-over";
  };

  const spawn = () => {
    const roll = Math.random();
    const dir = Math.random() < 0.5 ? 1 : -1;
    streaks.push({
      y: h * (0.08 + Math.random() * 0.84),
      x: dir === 1 ? -40 : w + 40,
      dir,
      speed: 0.45 + Math.random() * 0.6,
      tail: 120 + Math.random() * 180,
      kind: roll < 0.2 ? "broken" : roll < 0.3 ? "mutated" : "ok",
      at: 0.3 + Math.random() * 0.4,
      broke: null,
    });
  };

  const drawDots = (dt: number, scroll: number) => {
    d.clearRect(0, 0, w, h);
    if (pointer) {
      const halo = d.createRadialGradient(pointer.x, pointer.y, 0, pointer.x, pointer.y, 240);
      halo.addColorStop(0, "rgb(114 230 238 / 0.07)");
      halo.addColorStop(1, "rgb(114 230 238 / 0)");
      d.fillStyle = halo;
      d.fillRect(0, 0, w, h);
    }
    for (const p of particles) {
      p.y -= dt * 0.012 * p.z;
      p.x += dt * p.drift;
      if (p.y < -10) p.y += h + 20;
      if (p.x < -10) p.x += w + 20;
      if (p.x > w + 10) p.x -= w + 20;
      // Nearer particles move further with the scroll.
      let y = ((((p.y - scroll * p.z * 0.25) % (h + 20)) + h + 20) % (h + 20)) - 10;
      let x = p.x;
      if (pointer) {
        const dx = x - pointer.x;
        const dy = y - pointer.y;
        const dist = Math.hypot(dx, dy);
        if (dist < 140 && dist > 0.1) {
          const push = (1 - dist / 140) * 26 * p.z;
          x += (dx / dist) * push;
          y += (dy / dist) * push;
        }
      }
      const twinkle = 0.55 + 0.45 * Math.sin(t * 0.0012 + p.phase);
      if (p.big) {
        const r = 10 + p.z * 26;
        const soft = d.createRadialGradient(x, y, 0, x, y, r);
        soft.addColorStop(0, `rgb(143 240 245 / ${(0.09 * twinkle).toFixed(3)})`);
        soft.addColorStop(1, "rgb(143 240 245 / 0)");
        d.fillStyle = soft;
        d.fillRect(x - r, y - r, r * 2, r * 2);
        continue;
      }
      d.globalAlpha = (0.18 + p.z * 0.55) * twinkle;
      d.fillStyle = "#8ff0f5";
      const s = 0.7 + p.z * 1.5;
      d.fillRect(x - s / 2, y - s / 2, s, s);
    }
    d.globalAlpha = 1;

    for (let i = streaks.length - 1; i >= 0; i--) {
      const s = streaks[i];
      if (!s) continue;
      const color = s.kind === "broken" ? "#ff6d58" : s.kind === "mutated" ? "#e6f86a" : "#72e6ee";
      if (s.broke === null) {
        s.x += s.dir * s.speed * dt;
        const share = s.dir === 1 ? s.x / w : 1 - s.x / w;
        if (s.kind === "broken" && share >= s.at) s.broke = 0;
        const jitter = s.kind === "mutated" && Math.random() < 0.25 ? (Math.random() - 0.5) * 6 : 0;
        const y = s.y + jitter;
        const tailX = s.x - s.dir * s.tail;
        const grad = d.createLinearGradient(tailX, y, s.x, y);
        grad.addColorStop(0, "rgb(0 0 0 / 0)");
        grad.addColorStop(1, color);
        d.strokeStyle = grad;
        d.lineWidth = 1.2;
        d.globalAlpha = 0.85;
        d.beginPath();
        d.moveTo(tailX, y);
        d.lineTo(s.x, y);
        d.stroke();
        d.globalAlpha = 0.9;
        d.fillStyle = color;
        d.shadowColor = color;
        d.shadowBlur = 10;
        d.beginPath();
        d.arc(s.x, y, 1.8, 0, Math.PI * 2);
        d.fill();
        d.shadowBlur = 0;
        d.globalAlpha = 1;
        if (s.x < -s.tail - 60 || s.x > w + s.tail + 60) streaks.splice(i, 1);
      } else {
        // A broken request bursts where it broke and fades.
        s.broke += dt;
        const k = Math.min(1, s.broke / 700);
        for (let j = 0; j < 8; j++) {
          const a = (j / 8) * Math.PI * 2;
          d.globalAlpha = (1 - k) * 0.8;
          d.fillStyle = color;
          d.fillRect(s.x + Math.cos(a) * k * 24 - 1, s.y + Math.sin(a) * k * 24 - 1, 2, 2);
        }
        d.globalAlpha = 1;
        if (k >= 1) streaks.splice(i, 1);
      }
    }
  };

  let frame = 0;
  let last: number | null = null;
  let nextStreak = 600;

  const tick = (now: number) => {
    frame = 0;
    const dt = last === null ? 16 : Math.min(64, now - last);
    last = now;
    t += dt;
    // Ease the colours and the light towards the section's mood.
    const ease = 1 - Math.exp(-dt / 900);
    target.colors.forEach((c, i) => {
      const cur = shown[i];
      if (cur) shown[i] = mix(cur, c, ease);
    });
    light += (target.light - light) * ease;
    nextStreak -= dt;
    if (nextStreak <= 0) {
      spawn();
      nextStreak = 380 + Math.random() * 1100;
    }
    drawGlow();
    drawDots(dt, scrollY);
    run();
  };

  function run() {
    if (frame === 0 && !reduced.matches && document.visibilityState === "visible") {
      frame = requestAnimationFrame(tick);
    }
  }

  const still = () => {
    cancelAnimationFrame(frame);
    frame = 0;
    last = null;
    streaks.length = 0;
    pointer = null;
    drawGlow();
    drawDots(0, scrollY);
  };

  addEventListener("resize", () => {
    resize();
    if (reduced.matches) still();
  });
  addEventListener("scroll", pickMood, { passive: true });
  window.addEventListener(
    "pointermove",
    (ev: PointerEvent) => {
      if (ev.pointerType === "mouse") pointer = { x: ev.clientX, y: ev.clientY };
    },
    { passive: true },
  );
  document.documentElement.addEventListener("pointerleave", () => {
    pointer = null;
  });
  document.addEventListener("visibilitychange", () => {
    last = null;
    run();
  });
  reduced.addEventListener("change", () => {
    if (reduced.matches) still();
    else run();
  });

  resize();
  pickMood();
  if (reduced.matches) still();
  else run();
}
