# Control API

The control API runs next to the proxy, on the panel's port: `http://localhost:8090/api` by default. The panel, the [TypeScript client](test-helpers.md#client) and your scripts all use it.

```
curl -X PUT localhost:8090/api/arm -H 'content-type: application/json' -d '{"armed":true}'
curl -X POST localhost:8090/api/rules -H 'content-type: application/json' \
  -d '{"id":"slow-feed","module":"latency","path":"/api/feed","delay_ms":800}'
curl -X POST localhost:8090/api/playback/start -H 'content-type: application/json' \
  -d '{"scenario":"preset:subway-tunnel"}'
```

Rules and scenarios take the same fields as `[[rule]]` and `[[scenario]]` in `vulna.toml`, as JSON, with a scenario's blocks under `block`. The TypeScript types for every request and response are in `panel/src/bindings`, generated from the Rust types whenever `cargo test` runs.

## Security

The API has no authentication.

- It only answers requests whose `Host` is `localhost` or an IP address, and it rejects requests whose `Origin` is another host (anything but its own address or loopback), so a web page open in your browser can't drive it.
- It listens on `127.0.0.1` unless you pass `--panel-host` or set `[panel] listen`. `--host` moves only the proxy, and `--frontend-host` only the frontend.
- Anyone who can reach it can change your rules, read captured bodies (headers and cookies included) and, with the [Device view](device-view.md#security), watch and drive the device.

## Status, ARM and capture

| Method | Path | |
|---|---|---|
| GET | `/api/status` | the version, ARM and capture, the proxy and upstream addresses, the proxy's and the frontend's addresses for a phone on the network (`proxy_lan_urls`, `frontend_lan_urls`), the frontend for the Device view, whether this is `vulna --demo`, where edits are saved, the player, and the Device view's device |
| PUT | `/api/arm` | `{"armed": true}` or `false` |
| PUT | `/api/capture` | `{"enabled": true}` or `false` |

## Rules

| Method | Path | |
|---|---|---|
| GET, POST, PUT | `/api/rules` | list the rules, add one, or replace the whole list (to reorder it) |
| GET, PUT, DELETE | `/api/rules/{id}` | read, replace (the body may rename it), delete |
| POST | `/api/mutate/preview` | `{"mutations": [...], "rate": 20, "seed": 7, "body": "<JSON text>"}`: the document as a Mutate rule with those settings would change it, with the changes and the seed used. `seed` is optional |

## Scenarios and the player

| Method | Path | |
|---|---|---|
| GET, POST | `/api/scenarios` | list your scenarios, add one |
| GET, PUT, DELETE | `/api/scenarios/{id}` | read (presets too), replace (the body may rename it), delete. Presets answer 409 to PUT and DELETE |
| GET | `/api/scenarios/{id}/export?format=toml` | the scenario (a preset too) and the Rack rules it uses, as a file to download; `format=json` for JSON |
| POST | `/api/import` | `{"text": "<file>", "rename": true}`: adds a scenario file and the rules it uses, all or nothing, and answers with what it added. `rename` is optional |
| GET | `/api/presets` | the built-in scenarios |
| GET | `/api/playback` | the player: `state` (`stopped`, `playing` or `paused`), `scenario`, `position_ms`, `length_ms`, `loop`, `iteration`, the `active` blocks, and `at_ms`, the time the position was read |
| POST | `/api/playback/start` | `{"scenario": "ride", "at_ms": 0, "loop": true}`. `at_ms` and `loop` are optional, and `loop` applies to this run only |
| POST | `/api/playback/pause`, `/resume`, `/stop` | no body |
| POST | `/api/playback/seek` | `{"at_ms": 12000}`, within the current pass |
| POST | `/api/playback/loop` | `{"loop": false}`, for this run |

The playback calls answer with the player's new state. An unknown scenario gets a 404, a position past the end or a scenario with nothing to play a 422, and pause, resume, seek or loop with nothing loaded a 409. `active` holds block indices from 0. Between `playback` messages, which come when the player starts, stops, pauses, moves or crosses a block boundary, a client moves the playhead on by itself.

## Traffic and reports

| Method | Path | |
|---|---|---|
| GET | `/api/events?limit=N&after=SEQ` | the newest requests, oldest first. With `after`, the next page after that `seq`; every event carries one |
| GET | `/api/events/{seq}/body?run=RUN_ID` | the captured headers and bodies of one request, decoded for display; 404 when there are none. Pass the `run_id` from `/api/status` as `run` to get a 404 instead of another request's bodies after Vulna restarted |
| GET | `/api/har?broken=true` | the requests in the log as a [HAR](panel.md#har-export) 1.2 file to download. `broken=true` keeps only the ones a module fired on or whose body broke off |
| GET | `/api/report?format=json` | the [session report](ci.md#session-report) so far: `json` (the default), `markdown` (or `md`) or `junit` (or `xml`) |

## Device view

| Method | Path | |
|---|---|---|
| GET | `/api/device` | the device: which one (`source`: `chromium`, `android` or `ios`), its state, page and screen size, whose recording is served (`recorded`) and its span, the screenshot count, the Chromium, adb and scrcpy server found, the Android device mirrored, and whether iOS Simulators can be shown (`ios.available`), with the one shown |
| POST, DELETE | `/api/device/browser` | `{"viewport": {"width": 390, "height": 844, "scale": 3, "mobile": true}, "url": "http://localhost:8070/"}` starts Chromium and answers once it runs (`url` is optional). DELETE stops whichever device runs, or cancels a start |
| POST, DELETE | `/api/device/android` | `{"serial": "emulator-5554", "url": "http://localhost:8070/"}` mirrors an Android device and answers once it streams. Both are optional: the only device connected, and no page. DELETE stops whichever device runs |
| GET | `/api/device/android/devices` | the devices adb sees: `serial`, `state` (`device` when ready) and `model` |
| POST, DELETE | `/api/device/ios` | `{"udid": "80932C3F-...", "url": "http://localhost:8070/"}` shows an iOS Simulator, booting it if it isn't running, and answers once its screen comes. Both are optional: the booted simulator, or the only one, and no page. DELETE stops whichever device runs |
| GET | `/api/device/ios/devices` | the iOS Simulators `simctl` knows, booted ones first: `udid`, `name`, `runtime` (such as `iOS 26.5`) and `state` |
| POST | `/api/device/command` | input and navigation: `{"type": "navigate", "url": "..."}`, `reload`, `back`, `forward`, `viewport`, `mouse` and `key` |
| GET | `/api/device/frame?at=MS&pick=at` | the recorded frame shown at Unix time `MS` (`pick=prev` or `next` steps), with its time in `x-vulna-frame-at`. A JPEG from Chromium or an iOS Simulator; from Android a clip (`application/x-vulna-clip`), whose layout `encode_clip` in `crates/vulna-device/src/video.rs` describes. 404 when nothing was recorded then |
| GET, PUT | `/api/device/screenshots` | list the screenshots; `{"enabled": true}` switches them on |
| GET | `/api/device/screenshots/{id}?run=RUN_ID` | one screenshot: a JPEG from Chromium or an iOS Simulator, a clip from Android. `run` is optional, as for request bodies |
| GET | `/api/device/stream` | WebSocket: the live screen, described below |

The device calls answer:

- 409 when there is no Chromium (or no adb and scrcpy, or no Xcode for an iOS Simulator), when a device is already running or starting (or none is, for a command), and when a start is cancelled.
- 422 for a viewport out of range (or any viewport for an Android device), an address that isn't `http` or `https`, no Android device connected (or several, and no serial), no iOS Simulator (or several, with none or more than one booted, and no UDID) or an unknown UDID, any command but `navigate` and `reload` for an iOS Simulator, and `reload` before it has opened an address.
- 502 when Chromium or the Android device fails to start (an unknown serial, say) or doesn't answer, or when an iOS Simulator doesn't boot or its screen can't be read.

`/api/device/stream` sends the live screen as binary messages. Each one is a kind byte and the time (a little-endian `u64` of Unix milliseconds), then:

- kind 0: a JPEG, from Chromium or an iOS Simulator;
- kind 1: the H.264 configuration from Android: width and height as little-endian `u32`, the codec string as a length byte and ASCII, then the SPS and PPS;
- kind 2: an H.264 frame from Android: a byte that is 1 for a key frame, then the frame.

A viewer that joins, or falls behind, first gets the configuration and the frames since the last key frame. Commands go the other way as text, and a command that fails comes back as `{"error": "..."}`.

## The live feed

`GET /api/ws` is a WebSocket. It opens with a `hello` snapshot, then sends `event`, `body` (the body of a captured request ended, or a body broke off), `rules`, `scenarios`, `playback`, `armed`, `capture`, `device` and `screenshot` messages. A client that falls behind gets `lagged` followed by a fresh `hello`.

## Errors

Errors come back as `{"error": "..."}`. When a rule or scenario is refused because of one key (a value out of range, an id that is taken), the body also names that key in `field`, as `vulna.toml` spells it (`duration_ms`, `status`, `id`). For a scenario block it also gives the block's index, counted from 0, in `block`. A request body that isn't valid JSON for the endpoint, such as one with an unknown key, gets the message only.

```json
{"error": "scenario `ride`, block 2: status must be within 400..=599, got 302", "field": "status", "block": 1}
```

Rule and scenario edits are saved to `vulna.toml` the way the panel's are; see [what the panel writes back](configuration.md#what-the-panel-writes-back).
