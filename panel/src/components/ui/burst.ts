import { animate } from "motion/mini";
import { reducedMotion } from "../../lib/motion";
import { seconds } from "../../lib/tokens";

/**
 * A ring of sparks thrown out from the middle of `host`, after Animate UI's
 * Particles effect. Feedback for a switch that just turned something on; it
 * does nothing when the viewer asked for less motion.
 */
export function burst(host: HTMLElement, options: { count?: number; radius?: number } = {}): void {
  if (reducedMotion()) return;
  const count = options.count ?? 10;
  const radius = options.radius ?? 34;
  const duration = seconds("--t-burst", 700);
  const layer = document.createElement("span");
  layer.className = "burst";
  layer.setAttribute("aria-hidden", "true");
  host.append(layer);
  const sparks = Array.from({ length: count }, (_, i) => {
    const spark = document.createElement("i");
    layer.append(spark);
    const angle = (i / count) * Math.PI * 2 + Math.random() * 0.4;
    const r = radius * (0.7 + Math.random() * 0.5);
    const x = Math.cos(angle) * r;
    const y = Math.sin(angle) * r;
    return animate(
      spark,
      {
        transform: [
          "translate(0px, 0px) scale(0)",
          `translate(${String(x / 2)}px, ${String(y / 2)}px) scale(1)`,
          `translate(${String(x)}px, ${String(y)}px) scale(0)`,
        ],
        opacity: [0, 1, 0],
      },
      { duration, delay: i * 0.015, ease: "easeOut" },
    );
  });
  void Promise.all(sparks.map((s) => s.finished)).finally(() => {
    layer.remove();
  });
}
