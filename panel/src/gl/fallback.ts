import { token } from "../lib/tokens";
import { fibonacciSphere, mulberry32 } from "./common";

/**
 * A still picture of the particle sphere on a 2D canvas, for browsers without
 * WebGL, a GPU too slow to animate it, or a lost WebGL context. `fan` draws the
 * hero's filaments from its core; `tone` picks the colour.
 */
export function drawStaticSphere(
  canvas: HTMLCanvasElement,
  options: { fan: boolean; tone: "on" | "idle" | "fail"; points?: number },
): void {
  const ctx = canvas.getContext("2d");
  if (!ctx) return;
  const dpr = Math.min(2, window.devicePixelRatio || 1);
  const w = canvas.clientWidth;
  const h = canvas.clientHeight;
  if (w === 0 || h === 0) return;
  canvas.width = Math.round(w * dpr);
  canvas.height = Math.round(h * dpr);
  ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
  ctx.clearRect(0, 0, w, h);
  const color =
    options.tone === "fail"
      ? token("--gl-broken", "#ff6d58")
      : options.tone === "idle"
        ? token("--gl-safe", "#9aa0ad")
        : token("--gl-shell", "#5fd3df");
  const n = options.points ?? 900;
  const dirs = fibonacciSphere(n);
  const rand = mulberry32(7);
  const cx = options.fan ? w * 0.58 : w / 2;
  const cy = h / 2;
  const radius = Math.min(w, h) * (options.fan ? 0.4 : 0.38);
  const core = { x: cx - radius * 0.72, y: cy };
  ctx.globalCompositeOperation = "lighter";
  ctx.strokeStyle = color;
  ctx.fillStyle = color;
  for (let i = 0; i < n; i++) {
    const x = dirs[i * 3] ?? 0;
    const y = dirs[i * 3 + 1] ?? 0;
    const z = dirs[i * 3 + 2] ?? 0;
    // A slight tilt so the poles don't line up.
    const px = cx + (x * 0.96 + z * 0.28) * radius;
    const py = cy + (y * 0.97 - z * 0.1) * radius;
    const front = (z + 1) / 2;
    if (options.fan && x > -0.15 && rand() < 0.45) {
      ctx.globalAlpha = 0.05 + 0.06 * front;
      ctx.lineWidth = 0.5;
      ctx.beginPath();
      ctx.moveTo(core.x, core.y);
      ctx.lineTo(px, py);
      ctx.stroke();
    }
    ctx.globalAlpha = 0.25 + 0.6 * front;
    ctx.beginPath();
    ctx.arc(px, py, 0.6 + front * 0.9, 0, Math.PI * 2);
    ctx.fill();
  }
  if (options.fan) {
    const glow = ctx.createRadialGradient(core.x, core.y, 0, core.x, core.y, radius * 0.35);
    glow.addColorStop(0, color);
    glow.addColorStop(1, "transparent");
    ctx.globalAlpha = 0.5;
    ctx.fillStyle = glow;
    ctx.fillRect(core.x - radius, core.y - radius, radius * 2, radius * 2);
  }
  ctx.globalAlpha = 1;
  ctx.globalCompositeOperation = "source-over";
}
