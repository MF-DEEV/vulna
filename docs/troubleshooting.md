# Troubleshooting and FAQ

## Nothing shows up in the log

The app isn't talking to the proxy.

- Check the API URL the app actually uses. A build-time variable (`VITE_*`, `NEXT_PUBLIC_*`, `EXPO_PUBLIC_*`) needs the dev server restarted after you change it.
- A dev server proxy (Vite's `server.proxy`, Next.js `rewrites`) sends calls straight to the API unless its target is Vulna. See [Web apps](web.md#dev-server-proxies).
- Calls made on a server (Next.js server components, loaders) need the server's API URL pointed at the proxy too.
- On a device or an emulator, `localhost` is the device itself. See [Mobile apps](mobile.md) for the address to use.

In CI, `--expect 'scenario_fired>=1'` fails a run in which nothing reached the proxy, so this can't pass unnoticed.

## Requests show up, but nothing breaks

- Vulna starts SAFE. Arm it with the switch in the panel, `--arm`, or `armed = true`. The banner and the panel's top bar say which state it is in.
- The rule is switched off, or its `method`, `path` or `header` doesn't match. A `path` never includes the query string, and `*` doesn't cross a `/`: `/api/orders/*` doesn't match `/api/orders/7/items`. Use `**` for that.
- Another rule of the same module type fired first. Only one rule of each type fires on a request, the first in the list. See [how rules combine](rules.md#how-rules-combine).
- A Mutate rule found nothing to change. The drawer says why: the body wasn't JSON, was over 4 MiB, was compressed with zstd, or the answer was a 204 or a 304.

## The browser shows a CORS error instead of my error

Your API has to allow the app's origin for calls through the proxy, the same as without it. When the app runs in the [Device view](device-view.md) or on Vulna's frontend port, its origin is `http://localhost:8070`, which the API has to allow too. Vulna keeps the upstream's CORS headers on the errors it injects and leaves preflights alone for rules without a `method`.

## The panel changed my vulna.toml

That is how edits in the panel are kept: every change to a rule or a scenario is written to `vulna.toml`, so the team shares it. Start Vulna with `--no-save` when you're only trying things. `vulna run` never saves. See [what the panel writes back](configuration.md#what-the-panel-writes-back).

## An edit is refused with "changed outside Vulna"

You edited the rules or scenarios in `vulna.toml` while Vulna was running, and Vulna won't overwrite your changes. Restart Vulna to load the file.

## Vulna exits with "Address already in use"

Something else listens on 8080, 8090 or 8070. Pick other ports with `-p`, `--panel-port` and `--frontend-port`, or `0` to let the system choose. `vulna run` exits with 70 in that case.

## The panel says it was built without the panel

The release binary was built before `panel/dist` existed (a debug build reads the panel from disk instead). Build the panel, then Vulna:

```
cd panel && bun install && bun run build && cd ..
cargo build --release
```

## The Device view's frame is empty

- Vulna needs `--frontend` (or `[frontend] url`) to serve your app. The view says so when it's missing.
- The panel was opened from another device, and the frontend listens on `127.0.0.1`. Pass `--frontend-host 0.0.0.0`.
- The page's security policy blocks Vulna's script. The app still works, but the address bar stops following it, and the view tells you the page didn't report its address.

## Chromium, Android or iOS don't start

- Chromium: Vulna needs one. `npx playwright install chromium` puts one where Vulna looks, or name yours with `--chromium`.
- Android: Vulna needs adb and scrcpy 4 or later (`brew install scrcpy` and `brew install --cask android-platform-tools` on macOS), and a phone needs USB debugging on. The panel has to be open on `localhost` or `127.0.0.1` to decode the video.
- iOS: Vulna needs Xcode, not only the command line tools. `xcrun simctl list` should work in a terminal.

`curl localhost:8090/api/device` shows which tools Vulna found.

## Can Vulna break HTTPS traffic?

Vulna forwards to HTTPS upstreams, but your app talks to Vulna over plain HTTP: point the app at the proxy instead of at the API. Vulna doesn't intercept HTTPS with a certificate of its own the way Charles or Proxyman do.

## Does it work on Windows?

Not yet. Vulna is built and tested on macOS and Linux.

## Is it safe to run on a shared network?

The proxy, the panel and the frontend listen on `127.0.0.1` unless you ask otherwise. The control API has no authentication, and with body capture or the Device view on it serves headers, cookies and the device's screen. Keep the panel on `127.0.0.1` unless you trust the network.

## How do I make a run repeatable?

Set `seed` in `vulna.toml` or pass `--seed`. Probabilities, jitter and Mutate changes then come out the same for the same requests in the same order, and in scenarios at the same moments.
