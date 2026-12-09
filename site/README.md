# Vulna's landing page

A static page, built with Bun into `dist/`. Nothing here is deployed.

```
bun install
bun run dev      # build, then serve dist/ on http://127.0.0.1:19280 (SITE_PORT moves it)
bun run build    # dist/ only
```

The hero chart replays a real session: six shoppers on the [Halftone demo shop](../examples/shop/README.md) while `preset:subway-tunnel` plays, recorded with `vulna run`. `bun run record` records a new one into `src/data/` (the session, the report it wrote, and the presets). It needs a release build of Vulna (`VULNA_BIN`, or `../target/release/vulna`) and Playwright's Chromium (or `PLAYWRIGHT_CHROMIUM_PATH`), and uses ports 19240 and 19241 for the shop (`SHOP_WEB_PORT`, `SHOP_API_PORT`). `RECORD_SCENARIO` plays another scenario.

The page wears the panel's look: `src/styles/tokens.css` imports the panel's own tokens (`panel/src/styles/tokens.css`) and adds only page sizes, so restyling the panel restyles the page. The fonts (Geist Sans and Geist Mono, under the SIL Open Font License) come from `@fontsource` and are copied into `dist/fonts/` at build time.

The recordings are the README's, from `docs/media`. The build copies the ones `src/page.html` names (each video and its poster) into `dist/media/`, so the page is self-contained. A recording shows its poster until it scrolls into view and loads only then. Most play while they are in view; the smaller Device view ones, and all of them under `prefers-reduced-motion`, wait for their Play button. To change a recording, record its scene again (see `docs/media/README.md`) and rebuild.
