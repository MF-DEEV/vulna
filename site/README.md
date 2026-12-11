# Vulna's landing page

A static page, built with Bun into `dist/`, hosted on Vercel at https://vulna.vercel.app (the `vulna` project on the mf-deev account).

```
bun install
bun run dev      # build, then serve dist/ on http://127.0.0.1:19280 (SITE_PORT moves it)
bun run build    # dist/ only
```

The page opens on an illustration (`src/flow.ts`): a phone, Vulna and an API on one canvas, with requests going back and forth and each module doing its thing to them, while the phone's screen shows the result. It is drawn, not recorded, so it needs no media. The chart in the CI section replays a real session: six shoppers on the [Halftone test shop](../examples/shop/README.md) while `preset:subway-tunnel` plays, recorded with `vulna run`. `bun run record` records a new one into `src/data/` (the session, the report it wrote, and the presets). It needs a release build of Vulna (`VULNA_BIN`, or `../target/release/vulna`) and Playwright's Chromium (or `PLAYWRIGHT_CHROMIUM_PATH`), and uses ports 19240 and 19241 for the shop (`SHOP_WEB_PORT`, `SHOP_API_PORT`). `RECORD_SCENARIO` plays another scenario.

The page wears the panel's look: `src/styles/tokens.css` imports the panel's own tokens (`panel/src/styles/tokens.css`) and adds only page sizes, so restyling the panel restyles the page. The fonts (Geist Sans and Geist Mono, under the SIL Open Font License) come from `@fontsource` and are copied into `dist/fonts/` at build time. The icons are Tabler's (`@tabler/icons`, MIT), the set the panel uses: `src/page.html` names one as `@ICON(name)@`, or `@ICON(filled/name)@`, and the build inlines its SVG. Brand marks Tabler only draws as outlines (the Apple logo, Tux) come from Simple Icons (`simple-icons`, CC0) as `@ICON(si/slug)@`.

To deploy a new build, upload `dist/` as it is. Vercel needs no build step, and the build reads the panel's tokens and `docs/media`, so it runs here rather than on Vercel:

```
bun run build
cd dist && vercel link --yes --project vulna && vercel deploy --prod
```

`vercel link` writes `dist/.vercel`, which the next build deletes along with the rest of `dist/`; it only has to run again. The link preview (`og:` tags and `og.png`, a copy of `docs/brand/vulna-og.png`) uses absolute URLs on https://vulna.vercel.app; `SITE_URL` changes the address. The logo and favicon in `src/assets/` come from `scripts/brand/generate.py` (see `docs/brand/README.md`).

Behind it all runs a moving background (`src/backdrop.ts`): an aurora in the panel's colours that drifts, breathes darker and brighter and shifts with the section in view, drifting particles, and every few seconds a request crossing on a slow arc, now and then one that turns red-orange and fizzles out. It follows the canvas aurora on 21st.dev (pulkitxm/aurora-background). Motion comes from the `motion` library, the one the panel uses (`src/motion.ts`): blocks rise in as they arrive, the steps' line draws with the scroll and the report's figures count up. None of it runs under `prefers-reduced-motion`, and the illustration shows a still moment per module instead. On wide screens the panel section keeps its recordings in one spot while its features scroll past (`src/showcase.ts`).

The recordings are the README's, from `docs/media`. The build copies the ones `src/page.html` names (each video and its poster) into `dist/media/`, so the page is self-contained. A recording shows its poster until it scrolls into view and loads only then. Most play while they are in view; the smaller Device view ones, and all of them under `prefers-reduced-motion`, wait for their Play button. To change a recording, record its scene again (see `docs/media/README.md`) and rebuild.
