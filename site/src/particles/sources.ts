// What some shapes are made from: icons and text drawn on a canvas and read
// back as alpha masks, and a recording's poster read back as a grid of colours.

import type { Mask, Picture } from "./shapes.ts";

function context(width: number, height: number): CanvasRenderingContext2D {
  const canvas = document.createElement("canvas");
  canvas.width = width;
  canvas.height = height;
  const ctx = canvas.getContext("2d", { willReadFrequently: true });
  if (!ctx) throw new Error("no 2D canvas");
  return ctx;
}

function alphaOf(ctx: CanvasRenderingContext2D, width: number, height: number): Mask {
  const rgba = ctx.getImageData(0, 0, width, height).data;
  const alpha = new Uint8ClampedArray(width * height);
  for (let i = 0; i < alpha.length; i++) alpha[i] = rgba[i * 4 + 3] ?? 0;
  return { width, height, alpha };
}

/** A Tabler icon (its SVG source) stroked on a canvas `size` pixels square. */
export function iconMask(svg: string, size = 160): Mask {
  const ctx = context(size, size);
  const k = size / 24;
  ctx.scale(k, k);
  ctx.lineWidth = 1.6;
  ctx.lineCap = "round";
  ctx.lineJoin = "round";
  ctx.strokeStyle = "#fff";
  for (const m of svg.matchAll(/<path[^>]*\sd="([^"]+)"/g)) {
    const d = m[1] ?? "";
    if (d === "M0 0h24v24H0z") continue;
    ctx.stroke(new Path2D(d));
  }
  return alphaOf(ctx, size, size);
}

/** Text filled on a canvas, `height` pixels tall, in a font such as `500 "Unbounded"`. */
export function textMask(text: string, weight: number, family: string, height = 120): Mask {
  const font = `${String(weight)} ${String(height)}px ${family}`;
  const probe = context(1, 1);
  probe.font = font;
  const width = Math.ceil(probe.measureText(text).width + height * 0.2);
  const tall = Math.ceil(height * 1.2);
  const ctx = context(width, tall);
  ctx.font = font;
  ctx.fillStyle = "#fff";
  ctx.textBaseline = "middle";
  ctx.fillText(text, height * 0.1, tall / 2);
  return alphaOf(ctx, width, tall);
}

/** A picture, averaged down to `cols` × `rows` colours. */
export async function pictureOf(src: string, cols: number, rows: number): Promise<Picture> {
  const img = new Image();
  img.decoding = "async";
  img.src = src;
  await img.decode();
  const ctx = context(cols, rows);
  ctx.imageSmoothingEnabled = true;
  ctx.imageSmoothingQuality = "high";
  ctx.drawImage(img, 0, 0, cols, rows);
  return { cols, rows, rgba: ctx.getImageData(0, 0, cols, rows).data };
}
