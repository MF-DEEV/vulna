# The panel

Open `http://localhost:8090` while Vulna runs. The panel is built into the binary, served on the same port as the [control API](control-api.md), and has four tabs: Monitor, Device, Rack and Scenarios. The ARM switch in the top bar turns rule application on and off, and ⌘K (Ctrl K) opens a command palette for the common actions.

## Monitor

- Readouts: the request rate, the share of requests a module hit ("Hit by chaos", over the last 10 s), p95, and the 5xx answers of the last minute.
- A 60-second chart where every request is a stick, as tall as it took. Requests a module touched are hatched, and a dashed line with a label marks each change in a playing scenario's blocks.
- What is running: the scenario, where its playhead is and which blocks are on, or the Rack's modules.
- A request log you can filter to broken requests only, and freeze.
- A detail drawer for the request you pick: the original and the delivered status, the upstream's time next to the delay Vulna added, the rule that fired, and, with [body capture](#body-capture) on, the body the upstream sent next to the body the app received, with changed lines marked `-` and `+`.

Broken requests always carry a text tag (`500 injected`, `+1200ms`, `mutated 3`, `cut after 512 B`), so nothing depends on colour. A body that broke off is tagged `body cut off` even when no module fired.

## Rack

The Rack edits the [rules](rules.md) live, laid out like a modular synth. Each rule shows up as a module with a fader, knobs, a status picker, a method and a path, an on/off switch and a remove button.

- A Mutate module has a switch per mutation, a knob for the share of values it changes, a seed field, and "Preview on a sample". The preview runs the module's settings on a JSON document you can edit and shows it before and after; a seed you like can be kept on the module from there.
- A Drop module picks how the connection breaks, with a "cut after" field for `mid_body`.
- A Timeout module has a fader for the limit and a status picker.
- A Bandwidth module picks a profile and shows its rates, with fields for the rates and the round trip when it is `custom`.

"Add module" adds a Latency, Error, Drop, Timeout, Bandwidth, Offline or Mutate module. Changes apply to the running proxy right away and are [saved to `vulna.toml`](configuration.md#what-the-panel-writes-back), unless you started Vulna with `--no-save`. If a change is refused (an invalid path, a file edited by hand, or removing a rule a scenario uses), the reason shows next to the control and the module goes back to what Vulna actually runs.

## Scenarios and Device

The Scenarios tab is described in [Scenarios](scenarios.md#the-scenarios-tab), and the Device tab in [Device view](device-view.md).

## Keyboard

The panel works from about 400 px wide and with the keyboard alone.

- The arrow keys move through the log.
- Knobs and faders take the arrows, Page Up/Down, Home and End, as well as dragging and the scroll wheel.
- ⌘K opens a palette that arms and disarms Vulna, switches tabs, adds modules, turns rules on and off, moves a Bandwidth module to another profile, turns body capture on and off, exports the log as HAR, plays, pauses, resumes and stops scenarios, and opens the scenario import.

`prefers-reduced-motion` turns the panel's motion off.

## Body capture

Pass `--capture` (or set `[capture] enabled = true`, or flip it in the panel) and Vulna keeps the headers and bodies of each request: what the app sent, what the upstream answered, and what the app received.

- It keeps the first 64 KiB of each body (`max_body_kb`) and counts the rest.
- When an Error, Timeout or Drop rule keeps the upstream's response from the app, Vulna still reads its body in the background, so the drawer can show both.
- Bodies compressed with gzip, deflate or br are decoded for display. Other encodings, such as zstd, are shown as base64.
- Captures for all requests share a 64 MiB budget, and the oldest finished ones are dropped first when it fills up.
- Capture applies to requests that start after it is turned on, and like ARM it is never saved to `vulna.toml`.

Captured headers include `Authorization` and cookies, and the API that serves them has no login, so keep the panel on `127.0.0.1` while capture is on.

## HAR export

"Export HAR" above the request log downloads the requests Vulna still holds in its log (the last 5000) as a HAR 1.2 file, which browser dev tools and HTTP debuggers import. With "Broken only" on, only the broken requests go in; the ⌘K command always exports all of them. From a script:

```
curl -o run.har localhost:8090/api/har
```

- Each entry shows the request as the app sent it and the response as the app received it.
- `wait` is the time to the response headers, Vulna's added delay included, and `receive` is the body.
- With body capture on, entries also carry headers and decoded bodies, and binary bodies as base64. A body cut at the capture limit, or still arriving when you export, says so in its `comment`, and a body Vulna decoded from gzip, deflate or br reports the saved bytes in `compression`. Without capture, the URL uses the proxy's address and there are no headers.
- A request that got no response has status 0 and the reason in `_error`, the way Chrome marks failed requests.
- What Vulna did goes in a `_vulna` field that other tools ignore: the rules that fired with their tags (and, for a rule a scenario block turned on, its `scenario` with the block's index and track), the upstream's status and timing, how the body ended, and, when a module changed the response, the upstream's own response next to it.
- Connections an Offline rule reset as a whole aren't requests, so they are only counted in the log's `comment`, which also says how many requests lost their bodies to the capture budget.

The file is written a request at a time as it downloads. A second export waits for the first, and a download that stops reading for 30 seconds is dropped, so it can't hold up the rest.

## Working on the panel

The layout started from a static mockup, [docs/mockup/index.html](mockup/index.html), which you can open in a browser.

The panel is a SolidJS app in `panel/`. Build it before you build Vulna, or the binary serves only the API (and says so at `/`):

```
cd panel && bun install && bun run build
```

`bun run dev` in `panel/` serves it with hot reload and forwards `/api` to a running Vulna on port 8090 (set `VULNA_PANEL_URL` for another address). The Device view's frame stays empty there, since the frontend port lets only pages on the panel's own port frame the app. Chromium, Android and the iOS Simulator work.
