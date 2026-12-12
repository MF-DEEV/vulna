# Vulna's landing page

A static page, built with Bun into `dist/`, hosted on Vercel at https://vulna.vercel.app (the `vulna` project on the mf-deev account).

```
bun install
bun run dev      # build, then serve dist/ on http://127.0.0.1:19280 (SITE_PORT moves it)
bun run build    # dist/ only
```

The page opens with particles. Specks scattered over a dark screen fly together into the logo while the word "vulna" draws itself beside it; then the logo flies into the navigation and the particles stream off to build the hero's recording, a mosaic coloured from its poster, which fades into the real video once they settle (`src/particles/intro.ts`). It plays in full once a session (a key, a click or the wheel skips it) and as a short build of the recording after that. From there the same particles follow the scroll (`src/particles/director.ts`): each section names the shape they take and where, with an element marked `data-shape`, and between two sections the scroll drives the morph from one shape to the next. The hero's recording dissolves back into particles, which land on the sphere in the Monitor's recording before it fades in, then become the request path (phone, Vulna, API), the picked module's icon (they morph again when another module is picked), the subway tunnel's signal, a check mark for CI and the logo again at the end. Sections busy with recordings get faint stars instead. The shapes are generated in `src/particles/shapes.ts`; the logo uses the same numbers as `scripts/brand/generate.py`, so at rest the particles sit on the SVG's dots.

Behind them, each section has a sky of its own (`src/particles/nebula.ts`, settings in `src/particles/presets.ts`): a dark nebula and faint stars drawn by a shader at half resolution, blending into the next section's as the page scrolls. Both canvases use ogl (Unlicense), the WebGL library the panel uses. The chart in the CI section replays a real session: six shoppers on the [Halftone test shop](../examples/shop/README.md) while `preset:subway-tunnel` plays, recorded with `vulna run`. `bun run record` records a new one into `src/data/` (the session, the report it wrote, and the presets). It needs a release build of Vulna (`VULNA_BIN`, or `../target/release/vulna`) and Playwright's Chromium (or `PLAYWRIGHT_CHROMIUM_PATH`), and uses ports 19240 and 19241 for the shop (`SHOP_WEB_PORT`, `SHOP_API_PORT`). `RECORD_SCENARIO` plays another scenario.

The page wears the panel's look: `src/styles/tokens.css` imports the panel's own tokens (`panel/src/styles/tokens.css`) and adds only page sizes, so restyling the panel restyles the page. Body text is Geist Sans and Geist Mono, as in the panel; headlines are Unbounded, wide and round like the letters of the logo. All three are under the SIL Open Font License, come from `@fontsource` and are copied into `dist/fonts/` at build time. The icons are Tabler's (`@tabler/icons`, MIT), the set the panel uses: `src/page.html` names one as `@ICON(name)@`, or `@ICON(filled/name)@`, and the build inlines its SVG. Brand marks Tabler only draws as outlines come from Simple Icons (`simple-icons`, CC0) as `@ICON(si/slug)@`.

The particle canvas spends at most about 3.2 million pixels and the sky about 400,000, whatever the screen, and at rest they draw half as often, so a large monitor costs about what a laptop does. The hero's recording doesn't load until the opening has built it. Links to a section glide there with Lenis (MIT, `src/scroll.ts`), then put the section in the address and move keyboard focus to its heading. Under `prefers-reduced-motion` there is no opening, the sky holds still, the shapes change without moving, links jump and recordings wait for their Play button. Without WebGL, or when frames come too slowly, the canvases go away and each section shows a still gradient and still pictures instead (the `no-gl` class).

To deploy a new build, upload `dist/` as it is. Vercel needs no build step, and the build reads the panel's tokens and `docs/media`, so it runs here rather than on Vercel:

```
bun run build
cd dist && vercel link --yes --project vulna && vercel deploy --prod
```

`vercel link` writes `dist/.vercel`, which the next build deletes along with the rest of `dist/`; it only has to run again. The link preview (`og:` tags and `og.png`, a copy of `docs/brand/vulna-og.png`) uses absolute URLs on https://vulna.vercel.app; `SITE_URL` changes the address. The logo and favicon in `src/assets/` come from `scripts/brand/generate.py` (see `docs/brand/README.md`).

The recordings are the README's, from `docs/media`. The build copies the ones `src/page.html` names into `dist/media/`, each video and poster at both sizes, so the page is self-contained. Where a twice-as-wide version exists, the build adds it to the page: a `srcset` on the poster and `data-src-2x` on the video. A recording shows its poster until it scrolls into view and loads only then, picking the 2x file when it is shown wider, in device pixels, than the 1x file is (`src/sizes.ts`); `data-start` skips its first seconds the first time. Most play while they are in view; under `prefers-reduced-motion` all of them wait for their Play button. In the module list the recordings share one spot and cross-fade, and in the panel section they share one spot that stays in view while their features scroll past (`src/showcase.ts`). To change a recording, record its scene again (see `docs/media/README.md`) and rebuild.
