# Vulna

Vulna is a local reverse proxy for breaking your app's API traffic on purpose. You put it between your app and its API, add latency or return 500s, and watch how the app copes. A web panel shows the traffic live. Dropped connections, mangled JSON and offline mode are planned; see the roadmap in [docs/PLAN.md](docs/PLAN.md).

```
vulna --target https://api.example.com
```

Point your app's API URL at the proxy (`http://localhost:8080` by default) and every request shows up in the terminal. Rules live in `vulna.toml` next to your app, so the whole team breaks things the same way:

```toml
seed = 42                 # optional, makes probabilities reproducible
armed = false             # same as --arm when true

[proxy]
listen = "127.0.0.1:8080" # the default

[panel]
listen = "127.0.0.1:8090" # panel and control API, the default

[[upstream]]
name = "api"
url = "http://localhost:3000"

[[upstream]]
name = "auth"
url = "https://auth.example.com"
prefix = "/auth"          # longest matching prefix wins
strip_prefix = true

[[rule]]
id = "slow-feed"
module = "latency"
method = "GET"
path = "/api/feed"        # glob: * stays in one segment, ** crosses segments
delay_ms = 1200
jitter_ms = 300

[[rule]]
id = "orders-500"
module = "error"
path = "/api/orders/**"
probability = 30          # percent, default 100
status = 500              # any 4xx or 5xx
body = '{"error":"boom"}'   # optional, defaults to a small JSON error
header = { name = "x-beta", value = "1" }  # optional
enabled = true            # the default
```

Vulna starts in SAFE mode and passes traffic through untouched. Start it with `--arm` (or set `armed = true`) to apply the rules. Each rule rolls its own probability, and at most one rule per module fires on a request, so a request can be both slow and failing. The injected error still goes to the upstream first, so the log shows what the upstream answered next to what your app got. CORS headers from the upstream are kept on injected errors, and rules without a `method` leave CORS preflights alone, so a browser app sees the real status instead of a network error. Unknown or misspelled keys in `vulna.toml` are an error.

WebSockets and server-sent events are passed through. Run `vulna --help` for the rest of the flags.

## Panel

Open `http://localhost:8090` while Vulna runs. The Monitor view shows:
- request rate, how many requests a module hit, p95 and recent 5xx
- a 60-second chart where every request is a stick, with the ones a module touched hatched
- a log you can filter and freeze
- a detail drawer with the original and delivered status, upstream time next to the delay Vulna added, and the rule that fired

The Rack view edits the rules live: every rule is a module with a fader, knobs, a status picker, a method and path, an on/off switch and a remove button. "Add module" adds a Latency or Error module. Changes apply to the running proxy right away and are saved to the config file (unless you pass `--no-save`). If a change is refused (an invalid path, or a file edited by hand), the reason shows next to the control and the module goes back to what Vulna actually runs. The ARM switch in the top bar turns rule application on and off, and ⌘K (Ctrl K) opens a command palette for the common actions.

Broken requests always carry a text tag, so nothing depends on colour. The panel works from about 400 px wide and with the keyboard alone: arrow keys move through the log, and knobs and faders take arrows, Page Up/Down, Home and End as well as dragging and the scroll wheel.

The panel is built into the binary. Build it before the release binary, or the binary serves only the API:

```
cd panel && bun install && bun run build
cargo build --release
```

For panel work, `bun run dev` in `panel/` serves it with hot reload and forwards `/api` to a running `vulna` on port 8090 (set `VULNA_PANEL_URL` for another address).

## Control API

The control API runs next to the proxy, on `http://localhost:8090/api` by default, on the same port as the panel.

| Method | Path | |
|---|---|---|
| GET | `/api/status` | version, ARM state, proxy and upstream addresses |
| PUT | `/api/arm` | `{"armed": true}` or `false` |
| GET, POST, PUT | `/api/rules` | list rules, add one (same fields as `[[rule]]`, as JSON), replace the whole list to reorder |
| GET, PUT, DELETE | `/api/rules/{id}` | read, replace (the body may rename it), delete |
| GET | `/api/events?limit=N&after=SEQ` | the newest requests, oldest first; with `after`, the next page after that `seq` (every event carries one) |
| GET | `/api/ws` | WebSocket feed: a `hello` snapshot, then `event`, `rules` and `armed` messages; a client that falls behind gets `lagged` followed by a fresh `hello` |

```
curl -X PUT localhost:8090/api/arm -H 'content-type: application/json' -d '{"armed":true}'
curl -X POST localhost:8090/api/rules -H 'content-type: application/json' \
  -d '{"id":"slow-feed","module":"latency","path":"/api/feed","delay_ms":800}'
```

A rule change is checked first, then written to `vulna.toml`, and only then applied to the running proxy. If any step fails, nothing changes. Saving touches only the `[[rule]]` tables. Comments and other sections stay as they are, and so do rules you didn't change, comments included. A rule you edit is rewritten but keeps the comment above it. If the rules in the file were changed by hand while Vulna was running, the edit is refused with a 409 rather than overwriting them; restart Vulna to load the file. Without a config file, the first edit creates `./vulna.toml`. Pass `--no-save` to keep edits in memory. The ARM switch is never saved.

Rule ids may use letters, digits, `-`, `_`, `.` and `:`, up to 64 characters.

The API has no authentication. It only answers requests whose `Host` is `localhost` or an IP address, and it rejects requests with a non-local `Origin`, so a web page open in your browser can't drive it. It listens on `127.0.0.1` unless you pass `--panel-host` or set `[panel] listen`. `--host` only moves the proxy.

The TypeScript types for the API are generated from the Rust types into `panel/src/bindings` whenever `cargo test` runs. Commit them with the Rust change; CI fails when they are out of date.

## Status

Early development. Nothing is released yet, and the CLI, config format and API will change without notice. See [docs/PLAN.md](docs/PLAN.md) for the plan and roadmap, and [docs/mockup/index.html](docs/mockup/index.html) for a static mockup of the panel layout.

## Development

The Rust workspace lives in `crates/` and the panel (SolidJS, managed with bun) in `panel/`.

```
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test

cd panel
bun install
bun run typecheck && bun run lint && bun run format:check && bun run test && bun run build
```

## License

Licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE))
- MIT license ([LICENSE-MIT](LICENSE-MIT))

at your option.

Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in the work by you, as defined in the Apache-2.0 license, shall be dual licensed as above, without any additional terms or conditions.
