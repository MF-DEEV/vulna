import { deflateSync } from "node:zlib";

export type Style = "bands" | "dunes" | "grid" | "halftone" | "orbit" | "sun";

type Rgb = readonly [number, number, number];

const CRC_TABLE = Uint32Array.from({ length: 256 }, (_, n) => {
  let c = n;
  for (let k = 0; k < 8; k++) {
    c = c & 1 ? 0xed_b8_83_20 ^ (c >>> 1) : c >>> 1;
  }
  return c >>> 0;
});

function crc32(bytes: Uint8Array): number {
  let c = 0xff_ff_ff_ff;
  for (const b of bytes) {
    c = (CRC_TABLE[(c ^ b) & 0xff] ?? 0) ^ (c >>> 8);
  }
  return (c ^ 0xff_ff_ff_ff) >>> 0;
}

function chunk(type: string, data: Uint8Array): Uint8Array {
  const out = new Uint8Array(12 + data.length);
  const view = new DataView(out.buffer);
  view.setUint32(0, data.length);
  out.set(new TextEncoder().encode(type), 4);
  out.set(data, 8);
  view.setUint32(8 + data.length, crc32(out.subarray(4, 8 + data.length)));
  return out;
}

/** An 8-bit RGB PNG of `pixels`, row by row, three bytes per pixel. */
export function encodePng(
  width: number,
  height: number,
  pixels: Uint8Array | Uint8ClampedArray,
): Uint8Array<ArrayBuffer> {
  const header = new Uint8Array(13);
  const view = new DataView(header.buffer);
  view.setUint32(0, width);
  view.setUint32(4, height);
  header.set([8, 2, 0, 0, 0], 8);

  const stride = width * 3;
  const raw = new Uint8Array((stride + 1) * height);
  for (let y = 0; y < height; y++) {
    raw.set(pixels.subarray(y * stride, (y + 1) * stride), y * (stride + 1) + 1);
  }

  const parts = [
    Uint8Array.of(0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a),
    chunk("IHDR", header),
    chunk("IDAT", deflateSync(raw, { level: 6 })),
    chunk("IEND", new Uint8Array()),
  ];
  const png = new Uint8Array(parts.reduce((n, p) => n + p.length, 0));
  let at = 0;
  for (const part of parts) {
    png.set(part, at);
    at += part.length;
  }
  return png;
}

function hex(color: string): Rgb {
  const n = Number.parseInt(color.slice(1), 16);
  return [(n >> 16) & 0xff, (n >> 8) & 0xff, n & 0xff];
}

function mix(a: Rgb, b: Rgb, t: number): Rgb {
  return [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t];
}

const smooth = (edge0: number, edge1: number, x: number): number => {
  const t = Math.min(1, Math.max(0, (x - edge0) / (edge1 - edge0)));
  return t * t * (3 - 2 * t);
};

/** The colour at (u, v), both 0..1 across the print, for one style. */
function shade(style: Style, [paper, ink, deep]: readonly [Rgb, Rgb, Rgb], u: number, v: number) {
  switch (style) {
    case "bands": {
      const band = Math.floor(v * 9) / 8;
      return mix(paper, mix(ink, deep, band), smooth(0, 1, band * 1.1));
    }
    case "dunes": {
      let color = paper;
      for (let layer = 0; layer < 4; layer++) {
        const crest =
          0.38 + layer * 0.15 + 0.05 * Math.sin(u * (5 + layer) + layer * 1.7) * (1 - layer * 0.15);
        if (v > crest) color = mix(ink, deep, layer / 3);
      }
      return color;
    }
    case "grid": {
      const cols = 8;
      const cx = Math.floor(u * cols);
      const cy = Math.floor(v * cols * 1.25);
      const fx = (u * cols) % 1;
      const fy = (v * cols * 1.25) % 1;
      const gutter = fx < 0.08 || fy < 0.08;
      if (gutter) return paper;
      return (cx * 7 + cy * 3) % 10 === 0 ? deep : mix(paper, ink, ((cx + cy) % 3) * 0.35);
    }
    case "halftone": {
      const cell = 1 / 24;
      const gx = (u % cell) / cell - 0.5;
      const gy = ((v * 1.25) % cell) / cell - 0.5;
      const dist = Math.hypot(u - 0.5, v - 0.42);
      const radius = 0.48 * smooth(0.42, 0.05, dist);
      return Math.hypot(gx, gy) < radius ? (dist < 0.2 ? ink : deep) : paper;
    }
    case "orbit": {
      const d = Math.hypot(u - 0.56, (v - 0.46) * 1.25);
      const ring = Math.sin(d * 70) > 0.55 && d < 0.46;
      return ring ? mix(ink, deep, d * 2) : paper;
    }
    case "sun": {
      const horizon = 0.62;
      if (v > horizon) return mix(deep, paper, ((v - horizon) * 4) % 0.15 < 0.03 ? 0.25 : 0);
      const d = Math.hypot(u - 0.5, (v - horizon) * 1.25);
      return d < 0.24 ? ink : mix(paper, ink, smooth(0.9, 0, v) * 0.12);
    }
  }
}

/** A print in one of the styles, with a little paper grain so it weighs what a photo does. */
export function renderPrint(
  style: Style,
  palette: readonly [string, string, string],
  width: number,
  height: number,
  seed: number,
): Uint8Array<ArrayBuffer> {
  const colors = [hex(palette[0]), hex(palette[1]), hex(palette[2])] as const;
  const pixels = new Uint8ClampedArray(width * height * 3);
  let state = seed >>> 0 || 1;
  for (let y = 0; y < height; y++) {
    for (let x = 0; x < width; x++) {
      state ^= state << 13;
      state ^= state >>> 17;
      state ^= state << 5;
      const grain = ((state >>> 0) % 3) - 1;
      const [r, g, b] = shade(style, colors, x / width, y / height);
      const at = (y * width + x) * 3;
      pixels[at] = r + grain;
      pixels[at + 1] = g + grain;
      pixels[at + 2] = b + grain;
    }
  }
  return encodePng(width, height, pixels);
}
