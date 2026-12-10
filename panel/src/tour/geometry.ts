/** Where the spotlight, the card and the cursor go. Pure, for tests. */

export interface Rect {
  x: number;
  y: number;
  width: number;
  height: number;
}

export interface Size {
  width: number;
  height: number;
}

export interface Point {
  x: number;
  y: number;
}

/** Room around the target inside the spotlight. */
export const SPOT_PAD = 6;
/** The gap between the target and the card, and the card and the screen edge. */
export const GAP = 16;
/** Narrower than this, the card is a sheet at the bottom (or top) of the screen. */
export const SHEET_BELOW = 720;

/** The spotlight's hole: the target with some room, kept on screen. */
export function spotlight(target: Rect, viewport: Size, pad = SPOT_PAD): Rect {
  const x = Math.max(target.x - pad, 2);
  const y = Math.max(target.y - pad, 2);
  const right = Math.min(target.x + target.width + pad, viewport.width - 2);
  const bottom = Math.min(target.y + target.height + pad, viewport.height - 2);
  return { x, y, width: Math.max(right - x, 0), height: Math.max(bottom - y, 0) };
}

export type Side = "right" | "left" | "below" | "above" | "center" | "sheet-bottom" | "sheet-top";

/**
 * Where the card goes: beside the target where it fits without covering it
 * (right, left, below, above), else in the middle. On a narrow screen it is a
 * sheet along the bottom, or along the top when the target is low down.
 */
export function placeCard(
  target: Rect | null,
  card: Size,
  viewport: Size,
  gap = GAP,
): Point & { side: Side } {
  const clampX = (x: number) => Math.min(Math.max(x, gap), viewport.width - card.width - gap);
  const clampY = (y: number) => Math.min(Math.max(y, gap), viewport.height - card.height - gap);
  if (viewport.width < SHEET_BELOW) {
    const top = { x: gap, y: gap, side: "sheet-top" as const };
    const bottom = {
      x: gap,
      y: Math.max(viewport.height - card.height - gap, gap),
      side: "sheet-bottom" as const,
    };
    if (target === null) return bottom;
    // Below the target if it fits there, else above, else wherever is roomier.
    const below = viewport.height - (target.y + target.height);
    const above = target.y;
    const needs = card.height + 2 * gap;
    if (needs <= below) return bottom;
    if (needs <= above) return top;
    return above > below ? top : bottom;
  }
  const middle = {
    x: Math.max((viewport.width - card.width) / 2, gap),
    y: Math.max((viewport.height - card.height) / 2, gap),
    side: "center" as const,
  };
  if (!target) return middle;
  const fitsX = (x: number) => x >= gap && x + card.width <= viewport.width - gap;
  const fitsY = (y: number) => y >= gap && y + card.height <= viewport.height - gap;
  const right = target.x + target.width + gap;
  if (fitsX(right)) return { x: right, y: clampY(target.y), side: "right" };
  const left = target.x - gap - card.width;
  if (fitsX(left)) return { x: left, y: clampY(target.y), side: "left" };
  const below = target.y + target.height + gap;
  if (fitsY(below)) return { x: clampX(target.x), y: below, side: "below" };
  const above = target.y - gap - card.height;
  if (fitsY(above)) return { x: clampX(target.x), y: above, side: "above" };
  return middle;
}

/** Where the cursor's tip lands on a target: its middle, a touch low, where a hand would. */
export function aimAt(target: Rect): Point {
  return {
    x: target.x + target.width * 0.5,
    y: target.y + target.height * 0.55,
  };
}

/** How long the cursor takes to get somewhere: longer for longer trips, within limits. */
export function travelMs(from: Point, to: Point): number {
  const distance = Math.hypot(to.x - from.x, to.y - from.y);
  return Math.round(Math.min(Math.max(320 + distance * 0.55, 380), 950));
}

/** Cubic ease-in-out, as the recordings' cursor moves. */
export function easeInOut(t: number): number {
  return t < 0.5 ? 4 * t * t * t : 1 - (-2 * t + 2) ** 3 / 2;
}

/** Whether two rects differ by more than a pixel or so. */
export function moved(a: Rect | null, b: Rect | null, tolerance = 1.5): boolean {
  if (a === null || b === null) return a !== b;
  return (
    Math.abs(a.x - b.x) > tolerance ||
    Math.abs(a.y - b.y) > tolerance ||
    Math.abs(a.width - b.width) > tolerance ||
    Math.abs(a.height - b.height) > tolerance
  );
}
