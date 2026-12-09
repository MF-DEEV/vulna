/** Where a knob's sweep starts, in degrees clockwise from 3 o'clock. */
export const SWEEP_START = 135;
/** How far the sweep turns, in degrees. */
export const SWEEP = 270;

/**
 * The share of a knob's range at a point, given as its offset from the
 * centre (y grows downwards). Points in the gap at the bottom go to the
 * nearer end of the sweep.
 */
export function angleFraction(dx: number, dy: number): number {
  const deg = (Math.atan2(dy, dx) * 180) / Math.PI;
  const a = (((deg - SWEEP_START) % 360) + 360) % 360;
  if (a <= SWEEP) return a / SWEEP;
  return a > SWEEP + (360 - SWEEP) / 2 ? 0 : 1;
}
