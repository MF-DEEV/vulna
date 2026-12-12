import { describe, expect, test } from "bun:test";

import { pickSource } from "../src/sizes.ts";
import { budgetDpr } from "../src/particles/engine.ts";
import { skyScale } from "../src/particles/nebula.ts";
import { jpegSize, mediaNamedIn, withLargerMedia } from "../src/render.ts";

/** The smallest JPEG header that says how big the picture is. */
function jpeg(width: number, height: number): Uint8Array {
  return Uint8Array.from([
    0xff,
    0xd8, // SOI
    0xff,
    0xe0,
    0x00,
    0x04,
    0x00,
    0x00, // APP0, 2 bytes of data
    0xff,
    0xc0,
    0x00,
    0x0b,
    0x08,
    height >> 8,
    height & 255,
    width >> 8,
    width & 255,
    0x01,
    0x01,
    0x11,
    0x00,
  ]);
}

describe("recordings at two sizes", () => {
  test("reads a JPEG's size from its frame header", () => {
    expect(jpegSize(jpeg(2400, 1668))).toEqual({ width: 2400, height: 1668 });
    expect(jpegSize(Uint8Array.from([0xff, 0xd8, 0x00, 0x01]))).toBeNull();
  });

  test("offers the 2x video and poster only where the 2x poster exists", () => {
    const html = `<img
      src="./media/a.jpg" width="1200"><video data-src="./media/a.mp4"></video>
      <img src="./media/b.jpg"><video data-src="./media/b.mp4"></video>`;
    const widths: Record<string, number> = { "a.jpg": 1200, "a@2x.jpg": 2400, "b.jpg": 1000 };
    const out = withLargerMedia(html, (f) => widths[f] ?? null);
    expect(out).toContain('data-src="./media/a.mp4" data-src-2x="./media/a@2x.mp4"');
    expect(out).toContain('srcset="./media/a.jpg 1200w, ./media/a@2x.jpg 2400w"');
    expect(out).not.toContain("b@2x");
    // The build copies every size the page names.
    expect(mediaNamedIn(out)).toEqual(["a.jpg", "a.mp4", "a@2x.jpg", "a@2x.mp4", "b.jpg", "b.mp4"]);
  });

  test("loads the 2x file only where it shows more pixels than the 1x one has", () => {
    // A laptop's hero: 700 CSS pixels on a 2x screen needs the 2400-pixel file.
    expect(pickSource("a.mp4", "a@2x.mp4", 700, 2, 1200)).toBe("a@2x.mp4");
    // The same on a 1x screen, and a phone, do not.
    expect(pickSource("a.mp4", "a@2x.mp4", 700, 1, 1200)).toBe("a.mp4");
    expect(pickSource("a.mp4", "a@2x.mp4", 380, 3, 1200)).toBe("a.mp4");
    // Without a 2x file, the 1x one.
    expect(pickSource("a.mp4", undefined, 2000, 2, 1200)).toBe("a.mp4");
  });
});

describe("pixel budgets", () => {
  test("a laptop gets 1.5 device pixels, a big sharp screen about one", () => {
    expect(budgetDpr(1440, 900, 2)).toBe(1.5);
    expect(budgetDpr(2560, 1440, 2)).toBe(1);
    expect(budgetDpr(800, 600, 1)).toBe(1);
  });

  test("the sky never takes more than about 400,000 pixels", () => {
    for (const [w, h] of [
      [1440, 900],
      [2560, 1440],
      [3840, 2160],
      [400, 860],
    ] as const) {
      const k = skyScale(w, h);
      expect(k).toBeLessThanOrEqual(0.5);
      expect(w * k * (h * k)).toBeLessThanOrEqual(400_001);
    }
  });
});

const page = await Bun.file(new URL("../src/page.html", import.meta.url)).text();

describe("the page's recordings", () => {
  test("each one is declared at its poster's real size, so nothing gets cropped", async () => {
    const declared = [
      ...page.matchAll(
        /aspect-ratio: (\d+) \/ (\d+)">\s*<img\s+src="\.\/media\/([\w-]+)\.jpg"[^>]*?width="(\d+)"\s+height="(\d+)"/g,
      ),
    ];
    expect(declared.length).toBeGreaterThan(20);
    for (const [, aw, ah, name, w, h] of declared) {
      const file = Bun.file(new URL(`../../docs/media/${name ?? ""}.jpg`, import.meta.url));
      const size = jpegSize(new Uint8Array(await file.arrayBuffer()));
      expect({ name, w: Number(w), h: Number(h), aw: Number(aw), ah: Number(ah) }).toEqual({
        name,
        w: size?.width ?? 0,
        h: size?.height ?? 0,
        aw: size?.width ?? 0,
        ah: size?.height ?? 0,
      });
    }
  });
});
