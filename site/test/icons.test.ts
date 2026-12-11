import { describe, expect, test } from "bun:test";

import { fillIcons, iconsNamedIn, tidy } from "../src/icons.ts";

const page = await Bun.file(new URL("../src/page.html", import.meta.url)).text();
const tabler = (name: string) => {
  const [style, file] = name.includes("/") ? name.split("/") : ["outline", name];
  return Bun.file(
    new URL(
      `../node_modules/@tabler/icons/icons/${style ?? ""}/${file ?? ""}.svg`,
      import.meta.url,
    ),
  );
};

describe("icons", () => {
  test("tidies a Tabler SVG into an inline, hidden icon", async () => {
    const svg = tidy(await tabler("copy").text());
    expect(svg.startsWith('<svg class="icon" aria-hidden="true" focusable="false"')).toBe(true);
    expect(svg).not.toMatch(/\s(?:width|height)=/);
    expect(svg).not.toContain("icon-tabler");
    expect(svg).not.toContain('d="M0 0h24v24H0z"');
    expect(svg).not.toContain("\n");
  });

  test("finds each icon a page names once, filled ones by their folder", () => {
    expect(iconsNamedIn("@ICON(copy)@ @ICON(filled/player-play)@ @ICON(copy)@")).toEqual([
      "copy",
      "filled/player-play",
    ]);
  });

  test("swaps names for SVG and refuses a name it doesn't have", () => {
    const icons = new Map([["check", "<svg/>"]]);
    expect(fillIcons("a@ICON(check)@b", icons)).toBe("a<svg/>b");
    expect(() => fillIcons("@ICON(nope)@", icons)).toThrow(/no icon named nope/);
  });

  test("every icon the page names is in Tabler", async () => {
    const names = iconsNamedIn(page);
    expect(names.length).toBeGreaterThan(0);
    for (const name of names) expect(await tabler(name).exists()).toBe(true);
  });

  test("buttons that change their label hold every label from the start", () => {
    for (const button of page.matchAll(
      /<button[^>]*data-state="[a-z]+"[^>]*>[\s\S]*?<\/button>/g,
    )) {
      const faces = [...button[0].matchAll(/data-face="([a-z]+)"/g)].map((m) => m[1]);
      const state = /data-state="([a-z]+)"/.exec(button[0])?.[1];
      expect(faces.length).toBeGreaterThan(1);
      expect(faces).toContain(state);
    }
  });
});
