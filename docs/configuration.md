# Configuration

Vulna reads its settings from three places. A flag beats an environment variable, an environment variable beats `vulna.toml`, and `vulna.toml` beats the defaults.

## vulna.toml

Vulna loads `./vulna.toml` when it exists, or the file `--config` names. Keep it in your app's repo, so the whole team breaks things the same way. Unknown or misspelled keys are an error, and so is a file that doesn't parse.

Every section is optional. A file with all of them:

```toml
seed = 42        # optional: makes probabilities, jitter and mutations reproducible
armed = false    # true starts armed, like --arm

[proxy]
listen = "127.0.0.1:8080"

[panel]
listen = "127.0.0.1:8090"   # the panel and the control API

[capture]
enabled = false   # true is like --capture
max_body_kb = 64  # how much of each body is kept, up to 8192

[frontend]
url = "http://localhost:5173"   # your dev server, for the Device view
listen = "127.0.0.1:8070"

[device]
# Paths Vulna finds by itself; set them only to pick others. Each must exist.
# chromium = "/path/to/chrome"
# adb = "/path/to/adb"
# scrcpy_server = "/path/to/scrcpy-server"
screenshots = false   # true is like --screenshots

[[upstream]]
name = "api"
url = "http://localhost:3000"

[[upstream]]
name = "auth"
url = "https://auth.example.com"
prefix = "/auth"
strip_prefix = true

[[rule]]
id = "slow-feed"
module = "latency"
path = "/api/feed"
delay_ms = 1200

[[scenario]]
id = "deploy"
name = "Deploy"

[[scenario.block]]
track = "api"
start_ms = 0
duration_ms = 10000
module = "error"
status = 503
```

| Key | Default | |
|---|---|---|
| `seed` | none | the seed for probabilities, jitter and Mutate, in the Rack and in scenarios |
| `armed` | `false` | start armed. The panel's ARM switch is never written back |
| `[proxy] listen` | `127.0.0.1:8080` | where your app sends its API calls |
| `[panel] listen` | `127.0.0.1:8090` | the panel, with the control API under `/api` |
| `[capture] enabled` | `false` | keep headers and bodies for the panel's diff, see [the panel](panel.md#body-capture) |
| `[capture] max_body_kb` | `64` | per body, 1 to 8192 |
| `[frontend] url` | none | your app's frontend, for the [Device view](device-view.md) |
| `[frontend] listen` | `127.0.0.1:8070` | where Vulna serves that frontend |
| `[device] chromium` | the newest Chromium Playwright downloaded | for the Device view's browser |
| `[device] adb` | the Android SDK's, else `adb` on `PATH` | |
| `[device] scrcpy_server` | `SCRCPY_SERVER_PATH`, else the one in scrcpy's `share/scrcpy` | see [Android](device-view.md#android) |
| `[device] screenshots` | `false` | keep the screen whenever a module fires |

`[[rule]]` is described in [Rules and modules](rules.md) and `[[scenario]]` in [Scenarios](scenarios.md).

### Upstreams

`[[upstream]]` says where requests go. Each one has a `name`, a `url` (`http` or `https`), a `prefix` (`/` by default) and `strip_prefix` (`false` by default). The longest prefix that matches a request's path wins, and with `strip_prefix` the prefix is taken off before the request goes on: above, `/auth/login` goes to `https://auth.example.com/login`. A path in the `url` goes in front of every request path, so `url = "https://api.example.com/v2"` sends `/users` to `/v2/users`.

`--target` replaces the upstream mounted at `/`, or adds one. Vulna needs at least one upstream, from either place, and says so when it has none:

```
Error: no upstream configured: pass --target <URL>, add an [[upstream]] to vulna.toml, or try vulna --demo
```

Vulna talks to `https` upstreams over TLS with your system's certificates. Your app talks to Vulna over plain HTTP: Vulna doesn't terminate TLS or intercept HTTPS.

### What the panel writes back

When you change a rule or a scenario in the panel (or through the control API), Vulna checks the change, writes it to `vulna.toml`, and only then applies it. If a step fails, nothing changes.

- Saving touches only the `[[rule]]` and `[[scenario]]` tables, and writes the scenarios after the rules.
- Comments and other sections stay as they are, and so do the rules and scenarios you didn't change, comments included. A rule or scenario you edit is rewritten but keeps the comment above it.
- If the rules or scenarios in the file were changed by hand while Vulna was running, the edit is refused with a 409 instead of overwriting them. Restart Vulna to load the file.
- Without a config file, the first edit creates `./vulna.toml`.
- `--no-save` keeps edits in memory, so trying a rule out doesn't show up in `git diff`. `vulna run` never saves.
- ARM and body capture are never saved.

## Flags and environment variables

`vulna --help` and `vulna run --help` print these. Every flag works with `vulna` and with `vulna run`.

| Flag | Variable | |
|---|---|---|
| `--demo` | | try Vulna on its built-in demo app instead of your own. It can't be combined with `--target`, `--frontend` or `--config`, and leaves out `VULNA_TARGET`, `VULNA_FRONTEND` and `VULNA_CONFIG`. Nothing is read from or saved to `vulna.toml`, and the demo's own requests count in a `vulna run` report |
| `-t`, `--target <URL>` | `VULNA_TARGET` | the upstream at `/` |
| `-c`, `--config <PATH>` | `VULNA_CONFIG` | the config file. `./vulna.toml` when it exists |
| `-p`, `--port <PORT>` | `VULNA_PORT` | the proxy's port |
| `--host <IP>` | `VULNA_HOST` | the proxy's address. `0.0.0.0` lets other devices reach it |
| `--panel-port <PORT>` | `VULNA_PANEL_PORT` | the panel's and the control API's port |
| `--panel-host <IP>` | `VULNA_PANEL_HOST` | their address. The API has no authentication |
| `--frontend <URL>` | `VULNA_FRONTEND` | your app's frontend, for the Device view |
| `--frontend-port <PORT>` | `VULNA_FRONTEND_PORT` | where Vulna serves it |
| `--frontend-host <IP>` | `VULNA_FRONTEND_HOST` | its address |
| `--chromium <PATH>` | `VULNA_CHROMIUM` | the Device view's Chromium |
| `--adb <PATH>` | `VULNA_ADB` | adb, for Android devices |
| `--scrcpy-server <PATH>` | `VULNA_SCRCPY_SERVER` | scrcpy's server, for Android devices |
| `--screenshots` | | keep the screen whenever a module fires |
| `--no-save` | | keep edits made in the panel in memory |
| `--seed <N>` | `VULNA_SEED` | the seed, as `seed` in `vulna.toml` |
| `--arm` | | start armed |
| `--capture` | | turn body capture on |
| `-q`, `--quiet` | | don't print the request log |

`vulna run` adds its own flags (`--scenario`, `--loop`, `--duration`, `--report`, `--expect`, `--ready-file`, `--grace`), described in [CI](ci.md).

A port of `0` lets the system pick a free one. A host of `0.0.0.0` (or `::`) listens on every interface. The addresses `vulna run` hands to its command still use loopback.

## The terminal

Vulna prints a banner with its addresses, then one line per request, on stdout (on stderr under `vulna run`, so the command's stdout stays its own). The banner also lists the Device view's tools it found:

```
vulna 0.1.1
  proxy     http://localhost:8080
  panel     http://localhost:8090
  upstream  / -> http://localhost:3000 (target)
  config    vulna.toml
  saving    edits to vulna.toml
  rules     2 loaded, SAFE, traffic untouched (arm in the panel or pass --arm)
11:55:55.917  GET     200     <1ms  /api/feed
11:55:55.960  GET     200    802ms  /api/feed  << +800ms latency:slow-feed
11:55:56.805  GET     500     <1ms  /api/orders/7  << 500 error:orders-500 (upstream 200)
```

`-q` leaves out the request lines.
