import { describe, expect, test } from "bun:test";

import presets from "../src/data/presets.json";
import { escape, mediaNamedIn, renderPage, renderPresets, renderReport } from "../src/render.ts";
import { decode, type StoredSession } from "../src/session.ts";
import stored from "../src/data/session.json";

const report = await Bun.file(new URL("../src/data/report.md", import.meta.url)).text();
const page = await Bun.file(new URL("../src/page.html", import.meta.url)).text();

describe("render", () => {
  test("escapes markup", () => {
    expect(escape(`<a href="x">&</a>`)).toBe("&lt;a href=&quot;x&quot;&gt;&amp;&lt;/a&gt;");
  });

  test("lists every built-in scenario with its name and what it plays", () => {
    const html = renderPresets(presets);
    expect(html.match(/<dt>/g)).toHaveLength(5);
    expect(html).toContain("Subway tunnel <code>preset:subway-tunnel</code>");
    expect(html).toContain("<dd>30 s of a good connection");
  });

  test("takes the totals row from the Markdown report", () => {
    const html = renderReport(report);
    expect(html).toContain("<dt>Requests</dt>");
    expect(html.match(/<dd>/g)).toHaveLength(6);
    expect(html).toContain("<dd>1868</dd>");
    expect(renderReport("no table here")).toBe("");
  });

  test("fills every placeholder in the page", () => {
    const html = renderPage(page, {
      session: decode(stored as unknown as StoredSession),
      presets: presets,
      report,
    });
    expect(html).not.toMatch(/@[A-Z_]+@/);
    expect(html).toContain("https://github.com/MF-DEEV/vulna/blob/main/docs/getting-started.md");
    expect(() =>
      renderPage("@NOPE@", {
        session: decode(stored as unknown as StoredSession),
        presets: [],
        report,
      }),
    ).toThrow(/unknown placeholder/);
  });

  test("names every recording and poster the page shows, once", () => {
    const html = `<img src="./media/a.jpg"><video data-src="./media/a.mp4"></video><img src="./media/a.jpg"><img src="./assets/x.svg">`;
    expect(mediaNamedIn(html)).toEqual(["a.jpg", "a.mp4"]);
  });

  test("shows only recordings the README has, each with its poster and a description", async () => {
    const names = mediaNamedIn(page);
    expect(names.length).toBeGreaterThan(10);
    for (const name of names) {
      const file = Bun.file(new URL(`../../docs/media/${name}`, import.meta.url));
      expect(await file.exists()).toBe(true);
    }
    for (const video of names.filter((n) => n.endsWith(".mp4"))) {
      expect(names).toContain(video.replace(/\.mp4$/, ".jpg"));
    }
    // Every poster stands in for its recording, so it carries the description.
    for (const img of page.matchAll(/<img src="\.\/media\/[^"]+"[^>]*>/g)) {
      expect(img[0]).toMatch(/alt="[^"]{20,}"/);
    }
  });

  test("every recording loads only when asked, muted and inline", () => {
    const videos = [...page.matchAll(/<video[^>]*>/g)].map((m) => m[0]);
    expect(videos.length).toBeGreaterThan(10);
    for (const video of videos) {
      expect(video).toContain("muted");
      expect(video).toContain("playsinline");
      expect(video).toContain("loop");
      expect(video).toContain('preload="none"');
      expect(video).not.toContain(" src=");
      expect(video).not.toContain("autoplay");
    }
  });
});
