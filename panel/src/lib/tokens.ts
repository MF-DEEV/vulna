import { spring } from "motion";

/**
 * Reads the design tokens in styles/tokens.css from script: the canvas chart,
 * the WebGL scenes and motion's springs draw with the same values as the CSS.
 */

function raw(name: string): string {
  if (typeof document === "undefined") return "";
  return getComputedStyle(document.documentElement).getPropertyValue(name).trim();
}

/** A token as text, or `fallback` when it is not set. */
export function token(name: string, fallback: string): string {
  return raw(name) || fallback;
}

/** A unitless or `ms` token as a number. */
export function tokenNumber(name: string, fallback: number): number {
  const value = Number.parseFloat(raw(name));
  return Number.isFinite(value) ? value : fallback;
}

/** `#rrggbb` (or `#rgb`) as 0..1 channels; `null` for anything else. */
export function parseHex(color: string): [number, number, number] | null {
  const hex = color.trim().replace(/^#/, "");
  const full =
    hex.length === 3
      ? hex
          .split("")
          .map((c) => c + c)
          .join("")
      : hex;
  if (!/^[0-9a-f]{6}$/i.test(full)) return null;
  const n = Number.parseInt(full, 16);
  return [((n >> 16) & 255) / 255, ((n >> 8) & 255) / 255, (n & 255) / 255];
}

/** A colour token as 0..1 channels, for shaders. */
export function tokenRgb(name: string, fallback: string): [number, number, number] {
  return parseHex(token(name, fallback)) ?? parseHex(fallback) ?? [1, 1, 1];
}

/** The spring motion's `animate()` uses for UI movement. */
export function uiSpring(): { type: typeof spring; stiffness: number; damping: number } {
  return {
    type: spring,
    stiffness: tokenNumber("--spring-stiffness", 380),
    damping: tokenNumber("--spring-damping", 32),
  };
}

/** A duration token in seconds, for motion. */
export function seconds(name: string, fallbackMs: number): number {
  return tokenNumber(name, fallbackMs) / 1000;
}
