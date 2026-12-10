# The panel

Open `http://localhost:8090` while Vulna runs. The panel is built into the binary, served on the same port as the [control API](control-api.md), and has four tabs: Monitor, Device, Rack and Scenarios. The top bar shows where the proxy listens and the upstream it forwards to, with a button that copies the proxy's address. Its ARM switch turns rule application on and off, ⌘K (Ctrl K) opens a command palette for the common actions, and "Add module" (on every tab but the Rack, which has its own) opens the palette on the commands that add a module to the Rack.

## The tour

The first time the panel opens, a tour starts. It has eleven steps in four chapters:

- Connect: what Vulna does, and where to point a web app, an Android emulator, an iOS Simulator or a phone on Wi-Fi, with a line to copy for each.
- Break: turn ARM on, switch a rule on, watch the Monitor's sphere, and open a broken request.
- Device: start the app in Vulna's own Chromium, rewind the recording to a broken request, and play the subway tunnel scenario.
- CI: a `vulna run` around a test command, with a Playwright and a GitHub Actions example to copy.

The last card gives the command to put Vulna in front of your own API.

A spotlight sits on the control a step is about, and a card next to it says what it does. On a step with something to do, "Show me" sends a cursor that does it on the live panel, and "I'll do it" waits until the panel shows it done (Vulna armed, a rule on, a request picked, Chromium running, the scenario playing). Everything stays usable while the tour is on: the spotlight lets clicks through to the panel, and the card doesn't take over the page.

- Esc skips the tour while focus is on its card (or nowhere in particular). On the card, Right moves on once the step is done, Left goes back, and focus moves to each new card.
- The tour remembers its step across a reload. Once it is finished or skipped, it waits for ⌘K "Start the tour".
- Under `vulna --demo`, a skip from a real session on the same address doesn't count, so the tour starts again.
- The last card's "Undo the tour's changes" puts back ARM, the rule switches, the playing scenario and the browser as they were when the tour began, and removes a module the tour added. Rule settings you changed and modules you added yourself stay. Skip with changes still on, and a note offers the same undo.
- Under reduced motion (or "Pause the panel's motion") the cursor jumps instead of gliding, and the pictures on the cards hold still.

Steps that need a frontend (the Device view) are left out when Vulna has none.

## Monitor

The top of the Monitor is a dashboard:

- The hero card. Its chip says ARMED, SAFE, OFFLINE (the panel lost Vulna) or CONNECTING. A sphere of particles shows the live traffic: each request flows along a filament into the core, a request a module broke turns red-orange and flares or snaps off, a slow one drifts in, and a mutated one glitches. Hover a particle to see its request, click it to open the request's details, and drag to turn the sphere. Next to it: what is running (the scenario, where its playhead is and which blocks are on, or the Rack's modules), the share of requests a module hit ("Hit by chaos", over the last 10 s, with the change against the 10 s before), the p95, and a live waveform of the traffic. The button under it arms or disarms Vulna, or pauses, resumes and stops the playing scenario.
- A card for each module that is on, with a small sphere that moves the way the module breaks traffic and flares when its rule fires, how often it fired in the last 10 s, a switch, and a button that opens it in the Rack. Its chip says FIRING, or BREAKING for a module that keeps requests from a proper answer (Error, Drop, Timeout, Offline), IDLE when it hasn't fired in the last 10 s, and SAFE while Vulna is. A rule that only a playing scenario turned on says so instead of showing the switch. Up to four are shown; the rest are counted.
- A 60-second chart where every request is a stick, as tall as it took. Requests a module touched are drawn wider, with a faint hatched body and a red-orange cap, so a run of them still shows how long each one took. Injected errors reach the top. The picked request is marked in lime, and a dashed line with a label marks each change in a playing scenario's blocks.
- Throughput: the requests a second over the last minute in 5-second steps (the arrow keys move the highlighted step), and the request rate, the requests a module disturbed in the last 10 s and the 5xx answers of the last minute, each with an arrow for which way it went against the 10 s before.
- Activity: what Vulna just did, newest first: rules firing (counted per rule over 5 s), scenario blocks changing, ARM and body capture switching, and the connection dropping and coming back. An entry for a rule opens its newest request.
- Export: the request log as a [HAR file](#har-export) and the [session report](ci.md#session-report) as Markdown.

Below the dashboard:

- A request log you can filter to broken requests only, and freeze.
- A detail drawer for the request you pick, headed by what happened to it in a word (PASSED, SLOWED, BROKEN, MUTATED, CUT SHORT, NO RESPONSE, CLIENT LEFT, UPSTREAM DOWN or RESET): the original and the delivered status, the upstream's time next to the delay Vulna added, the rule that fired, and, with [body capture](#body-capture) on, the body the upstream sent next to the body the app received, with changed lines marked `-` and `+`.
- Endpoints: each endpoint's requests in the last 60 s, the last 5 minutes or the whole log, with how many reached the app whole (as a ring of ticks), how many a module broke, the p95, and "Inspect", which opens its newest broken request. Paths are grouped the way rules write them: a place that holds ids, or many slugs or file names, becomes `*`.

Broken requests always carry a text tag (`500 injected`, `+1200ms`, `mutated 3`, `cut after 512 B`), so nothing depends on colour. A body that broke off is tagged `body cut off` even when no module fired.

## Rack

The Rack edits the [rules](rules.md) live, laid out like a modular synth. Each rule shows up as a module with a fader, knobs, a status picker, a method and a path, an on/off switch and a remove button. A knob turns with a vertical drag, the wheel or the arrow keys, and a click or tap on its ring sets it to that point.

Each module has a small particle sphere that moves the way the module breaks traffic and flares when its rule fires. A chip shows its state: FIRING, or BREAKING when the module keeps requests from getting a proper answer; IDLE when it hasn't fired in the last 10 s; SAFE while Vulna is SAFE; UNKNOWN while the panel is disconnected; OFF; or SAVING while an edit is on its way. A module that is on also shows how often it fired in the last 10 s, and so does one a playing scenario turned on, which says so while its own switch stays off. Above the modules, the Rack counts how many are on and off, and the All, On and Off buttons filter the list. A module you switch under On or Off stays in view until you change the filter, and a module opened from ⌘K or the Monitor is always shown.

- A Mutate module has a switch per mutation, a knob for the share of values it changes, a seed field, and "Preview on a sample". The preview runs the module's settings on a JSON document you can edit and shows it before and after; a seed you like can be kept on the module from there.
- A Drop module picks how the connection breaks, with a "cut after" field for `mid_body`.
- A Timeout module has a fader for the limit and a status picker.
- A Bandwidth module picks a profile and shows its rates, with fields for the rates and the round trip when it is `custom`.

"Add module", the empty socket after the last module, adds a Latency, Error, Drop, Timeout, Bandwidth, Offline or Mutate module, each listed with what it does. (On the other tabs, "Add module" in the top bar does the same through ⌘K.) Changes apply to the running proxy right away and are [saved to `vulna.toml`](configuration.md#what-the-panel-writes-back), unless you started Vulna with `--no-save`. If a change is refused (an invalid path, a file edited by hand, or removing a rule a scenario uses), the reason shows next to the control and the module goes back to what Vulna actually runs.

## Scenarios and Device

The Scenarios tab is described in [Scenarios](scenarios.md#the-scenarios-tab), and the Device tab in [Device view](device-view.md).

## Keyboard

The panel works from about 400 px wide and with the keyboard alone.

- The arrow keys move through the log.
- Knobs and faders take the arrows, Page Up/Down, Home and End, as well as dragging and the scroll wheel.
- ⌘K opens a palette (the arrows move, Enter runs, Esc closes) that arms and disarms Vulna, starts the tour, switches tabs, adds modules, turns rules on and off, moves a Bandwidth module to another profile, turns body capture on and off, exports the log as HAR, plays, pauses, resumes and stops scenarios, opens the scenario import, and pauses the panel's motion.
- The Activity list holds still while focus is in it, as the request log does.

`prefers-reduced-motion`, or "Pause the panel's motion" in ⌘K, turns the panel's motion off: the particle spheres hold still and redraw only when the traffic they show changes, and the waveform stops. Without WebGL, or on a GPU too slow to animate them, the spheres are a still picture. They stop drawing while they are scrolled out of view or the tab is hidden.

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

The layout started from a static mockup, [docs/mockup/index.html](mockup/index.html), which you can open in a browser. The look (colours, glows, fonts, spacing, durations and easing) lives in one file, `panel/src/styles/tokens.css`, which the canvas chart and the WebGL scenes read too. The landing page in `site/` imports it as well, so a renamed or removed token changes the page too. The particle scenes use [OGL](https://github.com/oframe/ogl) and load as separate chunks when the Monitor shows them.

The panel is a SolidJS app in `panel/`. Build it before you build Vulna, or the binary serves only the API (and says so at `/`):

```
cd panel && bun install && bun run build
```

`bun run dev` in `panel/` serves it with hot reload and forwards `/api` to a running Vulna on port 8090 (set `VULNA_PANEL_URL` for another address). The Device view's frame stays empty there, since the frontend port lets only pages on the panel's own port frame the app. Chromium, Android and the iOS Simulator work.
