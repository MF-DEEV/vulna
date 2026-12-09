import { describe, expect, test } from "bun:test";

import presets from "../src/data/presets.json";
import { escape, renderPage, renderPresets, renderReport } from "../src/render.ts";
import { decode, type StoredSession } from "../src/session.ts";
import stored from "../src/data/session.json";

const report = await Bun.file(new URL("../src/data/report.md", import.meta.url)).text();
const page = await Bun.file(new URL("../src/page.html", import.meta.url)).text();

describe("render", () => {
  test("escapes markup", () => {
    expect(escape(`<a href="x">&</a>`)).toBe("&lt;a href=&quot;x&quot;&gt;&amp;&lt;/a&gt;");
  });

  test("lays every preset's blocks out on its tracks", () => {
    const html = renderPresets(presets);
    expect(html.match(/class="preset"/g)).toHaveLength(5);
    expect(html).toContain('<span class="lane-label">api</span>');
    expect(html).toContain('style="left:50.000%;width:16.667%"');
  });

  test("takes the totals row from the Markdown report", () => {
    const html = renderReport(report);
    expect(html).toContain('<th scope="col">Requests</th>');
    expect(html.match(/<td>/g)).toHaveLength(6);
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
});
