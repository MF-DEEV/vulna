import { defineConfig } from "vite";
import solid from "vite-plugin-solid";

// `bun run dev` serves the panel with hot reload and forwards the API to a
// running `vulna` (panel port 8090 by default).
const api = process.env["VULNA_PANEL_URL"] ?? "http://127.0.0.1:8090";

export default defineConfig({
  plugins: [solid()],
  server: {
    proxy: {
      "/api": { target: api, ws: true },
    },
  },
  build: {
    target: "es2022",
    // Keep every asset a real file: the panel's CSP allows fonts from 'self' only.
    assetsInlineLimit: 0,
    // The panel has no dynamic imports, so Vite's preload polyfill would be
    // dead code (and third-party code to list in the notices).
    modulePreload: { polyfill: false },
  },
});
