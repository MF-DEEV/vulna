# Vulna's landing page

A static page, built with Bun into `dist/`. Nothing here is deployed.

```
bun install
bun run dev      # build, then serve dist/ on http://127.0.0.1:19280 (SITE_PORT moves it)
bun run build    # dist/ only
```

The hero chart replays a real session: six shoppers on the [Halftone demo shop](../examples/shop/README.md) while `preset:subway-tunnel` plays, recorded with `vulna run`. `bun run record` records a new one into `src/data/` (the session, the report it wrote, and the presets). It needs a release build of Vulna (`VULNA_BIN`, or `../target/release/vulna`) and Playwright's Chromium (or `PLAYWRIGHT_CHROMIUM_PATH`), and uses ports 19240 and 19241 for the shop (`SHOP_WEB_PORT`, `SHOP_API_PORT`). `RECORD_SCENARIO` plays another scenario.

The look is a proposal, not a decided identity. Every colour, font, size and timing is in `src/styles/tokens.css`. The fonts (Geist Sans, Geist Mono and Departure Mono, under the SIL Open Font License) come from `@fontsource` and are copied into `dist/fonts/` at build time.
