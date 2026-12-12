// Builds the site into dist/: fills src/page.html with the recorded session's
// numbers, the presets and the report, then bundles it with Bun.
//
//   bun scripts/build.ts            build dist/
//   bun scripts/build.ts --serve    build, then serve dist/ on SITE_PORT (19280)
import { cp, mkdir, rm } from "node:fs/promises";
import { join } from "node:path";

import { fillIcons, iconPath, iconsNamedIn, tidy } from "../src/icons.ts";
import { type Preset, jpegSize, mediaNamedIn, renderPage, withLargerMedia } from "../src/render.ts";
import { type StoredSession, decode } from "../src/session.ts";

const root = join(import.meta.dir, "..");
const src = join(root, "src");
const dist = join(root, "dist");
/** The font files fonts.css names, preloaded ones first. */
const FONTS = [
  ["unbounded", "unbounded-latin-500-normal"],
  ["geist-sans", "geist-sans-latin-400-normal"],
  ["geist-sans", "geist-sans-latin-200-normal"],
  ["geist-sans", "geist-sans-latin-300-normal"],
  ["geist-sans", "geist-sans-latin-500-normal"],
  ["geist-mono", "geist-mono-latin-400-normal"],
] as const;
/** The README's recordings, which the page shows from media/. */
const MEDIA = join(root, "../docs/media");
/** Where the page is hosted; link previews need absolute URLs. */
const SITE_URL = process.env["SITE_URL"] ?? "https://vulna.vercel.app";

const page = await Bun.file(join(src, "page.html")).text();
const rendered = renderPage(page, {
  session: decode((await Bun.file(join(src, "data/session.json")).json()) as StoredSession),
  presets: (await Bun.file(join(src, "data/presets.json")).json()) as Preset[],
  report: await Bun.file(join(src, "data/report.md")).text(),
});
// The icons the page names (Tabler, and Simple Icons for brands), as inline SVG.
const icons = new Map<string, string>();
for (const name of iconsNamedIn(rendered)) {
  icons.set(name, tidy(await Bun.file(join(root, "node_modules", iconPath(name))).text()));
}
// Posters' real widths, so each recording can offer its 2x version.
const widths = new Map<string, number | null>();
for (const m of rendered.matchAll(/\.\/media\/([\w.-]+)\.(?:jpg|mp4)/g)) {
  for (const file of [`${m[1] ?? ""}.jpg`, `${m[1] ?? ""}@2x.jpg`]) {
    if (widths.has(file)) continue;
    const poster = Bun.file(join(MEDIA, file));
    widths.set(
      file,
      (await poster.exists())
        ? (jpegSize(new Uint8Array(await poster.arrayBuffer()))?.width ?? null)
        : null,
    );
  }
}
const html = withLargerMedia(fillIcons(rendered, icons), (file) => widths.get(file) ?? null);
const entry = join(src, "index.html");
await Bun.write(entry, html);

await rm(dist, { recursive: true, force: true });
const result = await Bun.build({
  entrypoints: [entry],
  outdir: dist,
  minify: true,
  sourcemap: "none",
  // Fonts and recordings stay files of their own, copied below.
  external: ["./fonts/*", "./media/*"],
});
if (!result.success) {
  for (const log of result.logs) console.error(log);
  process.exit(1);
}
await mkdir(join(dist, "fonts"), { recursive: true });
for (const [pkg, file] of FONTS) {
  await cp(
    join(root, "node_modules/@fontsource", pkg, "files", `${file}.woff2`),
    join(dist, "fonts", `${file}.woff2`),
  );
}
// The recordings the page names, and their posters.
await mkdir(join(dist, "media"), { recursive: true });
const named = mediaNamedIn(html);
for (const file of named) {
  await cp(join(MEDIA, file), join(dist, "media", file));
}
// The link preview image, from the logo's files.
await cp(join(root, "../docs/brand/vulna-og.png"), join(dist, "og.png"));
const preview = [
  `<meta property="og:type" content="website">`,
  `<meta property="og:url" content="${SITE_URL}/">`,
  `<meta property="og:title" content="Vulna">`,
  `<meta property="og:description" content="See what your app does when its API fails.">`,
  `<meta property="og:image" content="${SITE_URL}/og.png">`,
  `<meta property="og:image:width" content="1200">`,
  `<meta property="og:image:height" content="630">`,
  `<meta name="twitter:card" content="summary_large_image">`,
].join("");
// Bun's HTML bundler resolves every link, so the font preloads go in after it.
const preloads = FONTS.slice(0, 2)
  .map(([, f]) => f)
  .map(
    (f) => `<link rel="preload" href="./fonts/${f}.woff2" as="font" type="font/woff2" crossorigin>`,
  )
  .join("");
const built = join(dist, "index.html");
await Bun.write(
  built,
  (await Bun.file(built).text()).replace("</head>", `${preloads}${preview}</head>`),
);
let bytes = 0;
for (const output of result.outputs) bytes += output.size;
console.log(
  `dist/: ${String(result.outputs.length)} files, ${String(Math.round(bytes / 1024))} KiB`,
);

if (process.argv.includes("--serve")) {
  const port = Number(process.env["SITE_PORT"] ?? 19280);
  Bun.serve({
    port,
    hostname: "127.0.0.1",
    async fetch(req) {
      const path = new URL(req.url).pathname;
      const file = Bun.file(join(dist, path === "/" ? "index.html" : path));
      return (await file.exists())
        ? new Response(file)
        : new Response("Not found", { status: 404 });
    },
  });
  console.log(`http://127.0.0.1:${String(port)}/`);
}
