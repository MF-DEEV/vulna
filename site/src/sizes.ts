// Which file of a recording to load, kept apart from clips.ts so it can be
// tested without a browser.

/**
 * The file a clip should load: its 2x version (data-src-2x) when the clip is
 * shown wider, in device pixels, than its 1x file is, so big and sharp
 * screens get every pixel and phones don't download what they can't show.
 */
export function pickSource(
  small: string | undefined,
  large: string | undefined,
  shownWidth: number,
  pixelRatio: number,
  smallWidth: number,
): string | undefined {
  if (large === undefined || small === undefined) return small ?? large;
  return shownWidth * pixelRatio > smallWidth * 1.1 ? large : small;
}
