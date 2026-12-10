# Web apps

Put Vulna in front of your API and point the app's API base URL at the proxy:

```
vulna --target http://localhost:3000
```

The proxy is `http://localhost:8080`. Wherever your app reads its API URL (`VITE_API_URL`, `NEXT_PUBLIC_API_URL`, a config file), set it to that address, reload the app and use it. Every call shows up in the terminal and on the panel's Monitor, at `http://localhost:8090`.

## Calls the browser makes

Calls from the browser to `http://localhost:8080` are cross-origin, from your dev server's origin to the proxy's. Vulna passes your API's CORS headers through, so the API has to allow the app's origin, as it would in production. A few details make injected failures look like real ones instead of CORS errors:

- Rules without a `method` leave CORS preflights alone.
- An injected Error or Timeout answer keeps the upstream's CORS headers. A Timeout whose upstream never answered allows the request's `Origin`, credentials included.

## Calls the server makes

Calls made on a server (Next.js server components, route handlers, `getServerSideProps`, a Remix loader) come from Node, not from the browser. They go through Vulna only when the server's API URL points at the proxy too, often a separate variable from the public one. Server calls don't need CORS.

## Dev server proxies

A dev server that forwards API calls itself (Vite's `server.proxy`, Next.js `rewrites`, webpack's `devServer.proxy`) sends them straight to the API, past Vulna. Point that proxy's target at Vulna instead:

```ts
// vite.config.ts
export default defineConfig({
  server: {
    proxy: { "/api": "http://localhost:8080" },
  },
});
```

The app keeps calling `/api` on its own origin, the dev server forwards the call to Vulna, and Vulna forwards it to the API.

## Several APIs

An app that talks to more than one backend (an API, an auth server) can send them all through one proxy, by path:

```toml
[[upstream]]
name = "api"
url = "http://localhost:3000"

[[upstream]]
name = "auth"
url = "https://auth.example.com"
prefix = "/auth"
strip_prefix = true
```

The app then calls `http://localhost:8080/auth/login` for `https://auth.example.com/login`. See [Upstreams](configuration.md#upstreams).

## Seeing the app next to its traffic

Pass your dev server's address and Vulna serves the app on a port of its own, framed in the panel's Device tab:

```
vulna --target http://localhost:3000 --frontend http://localhost:5173
```

Open `http://localhost:8090`, go to Device, and use the app there. Pick a broken request in the log and its details open next to the screen. The [Device view](device-view.md) guide has the details, including what this means for CORS (the app now runs on `http://localhost:8070`) and how to run the app in a Chromium that records the screen.

## Testing

[`vulna run`](ci.md) plays a scenario around a test command, and the [Playwright helper](test-helpers.md#playwright) switches rules on for a single test and puts them back afterwards. The [test shop's tests](../packages/playwright/e2e/shop.e2e.ts) use both.
