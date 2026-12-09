# Vulna

Vulna is a local reverse proxy for breaking your app's API traffic on purpose. You put it between your app and its API, then add latency, return 500s, drop connections, time out, mangle the JSON it sends back, slow the network down to EDGE or cut it off, play scenarios that change all of that over time, and watch how the app copes. A web panel shows the traffic live. To try it on an app made for breaking, run [Halftone](examples/shop), the demo shop. See the roadmap in [docs/PLAN.md](docs/PLAN.md) for what comes next.

```
vulna --target https://api.example.com
```

Point your app's API URL at the proxy (`http://localhost:8080` by default) and every request shows up in the terminal. Rules live in `vulna.toml` next to your app, so the whole team breaks things the same way:

```toml
seed = 42                 # optional, makes probabilities, jitter and mutations reproducible
armed = false             # same as --arm when true

[proxy]
listen = "127.0.0.1:8080" # the default

[panel]
listen = "127.0.0.1:8090" # panel and control API, the default

[capture]
enabled = false           # same as --capture when true
max_body_kb = 64          # how much of each body is kept, up to 8192

[frontend]
url = "http://localhost:5173"  # your dev server, for the Device view; same as --frontend
listen = "127.0.0.1:8070"      # the default; --frontend-host and --frontend-port

[device]
chromium = "/path/to/chrome"   # optional, same as --chromium; Playwright's Chromium by default
adb = "/path/to/adb"           # optional, same as --adb; the Android SDK's or the one on PATH by default
scrcpy_server = "/path/to/scrcpy-server"  # optional, same as --scrcpy-server; the one beside scrcpy by default
screenshots = false            # same as --screenshots when true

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

[[rule]]
id = "flaky-upload"
module = "drop"
path = "/api/upload"
probability = 20
mode = "mid_body"         # before_headers (the default), mid_body or hang
after_bytes = 1024        # mid_body only; halfway through when left out

[[rule]]
id = "slow-gateway"
module = "timeout"
path = "/api/search"
after_ms = 5000           # give up 5 s after the request arrived
status = 504              # the default; any 4xx or 5xx

[[rule]]
id = "slow-images"
module = "bandwidth"
path = "/img/**"
profile = "3g"            # edge, 3g (the default), 4g, wifi or custom

[[rule]]
id = "hotel-wifi"
module = "bandwidth"
profile = "custom"
down_kbps = 256           # custom only, required
up_kbps = 64              # custom only; down_kbps when left out
latency_ms = 300          # custom only; none when left out
enabled = false

[[rule]]
id = "airplane-mode"
module = "offline"        # path "**" by default: the whole network goes
enabled = false

[[rule]]
id = "profile-junk"
module = "mutate"
path = "/api/user/*"
probability = 50
mutations = ["null", "wrong_type", "missing_key"]  # all six by default
rate = 20                 # percent of the values in a body, default 10
seed = 7                  # optional: change every response the same way
```

Vulna starts in SAFE mode and passes traffic through untouched. Start it with `--arm` (or set `armed = true`) to apply the rules. Each rule rolls its own probability, and at most one rule per module fires on a request, so a request can be both slow and failing. The injected error still goes to the upstream first, so the log shows what the upstream answered next to what your app got. CORS headers from the upstream are kept on injected errors, and rules without a `method` leave CORS preflights alone, so a browser app sees the real status instead of a network error. Unknown or misspelled keys in `vulna.toml` are an error.

## Drop and Timeout

A Drop rule breaks the connection instead of the response. The request still reaches the upstream first, so it looks like an answer that got lost on its way back, the same as for Error. There are three modes:

- `before_headers` closes the connection without writing anything. curl reports "empty reply from server", Node "socket hang up", and a browser a network error. Clients retry a request whose reused keep-alive connection closes without a reply (curl and browsers do it even for POST), so the upstream can see such a request twice, and with a `probability` below 100 the retry may get through.
- `mid_body` sends the headers and part of the body, then closes the connection. With a `content-length`, the cut comes halfway (or after `after_bytes`, and always at least one byte short), so the app gets a body shorter than announced. Without one, every byte goes out (up to `after_bytes`, if set) but the end of the chunked body never does. The log tags it `cut by N B` or `cut before the end`. An endless stream (server-sent events, say) is therefore only cut with `after_bytes`. Vulna waits a second after the last byte before cutting, so the connection can write it out. A client that reads more slowly than that may get fewer bytes than the log says were sent. A response that has no body (HEAD, 204, 304), or a body of unknown length to an HTTP/1.0 client, is closed before the headers instead, since a cut couldn't be seen there.
- `hang` keeps the connection open and never answers. The request shows up in the log as soon as Vulna starts holding it, and the app waits until it gives up. Vulna lets go after 10 minutes, or when it shuts down.

Over HTTP/2 (h2c), closing and cutting reset only that request's stream, and the connection carries on.

A Timeout rule gives up `after_ms` after the request arrived and answers `status` (504 Gateway Timeout by default). The answer is a small JSON error, `{"error":"Gateway Timeout","status":504}`, sent with `cache-control: no-store`. It's what a gateway in front of a slow backend does.
- If the upstream answers in time, its response is held until the limit and then replaced, and the log shows what it answered.
- If it doesn't, Vulna stops waiting for it and lets that request go.
- The answer keeps the upstream's CORS headers. When there are none (the upstream never answered, or couldn't be reached), it allows the request's `Origin`, credentials included, so a browser app sees the status and not a CORS error.

When several kinds fire on one request:
- Timeout's answer replaces Error's.
- Latency adds its delay on top of Drop or Timeout, and a Timeout's wait still happens before a Drop closes or holds the connection.
- Drop applies to whatever comes back from below. A `mid_body` cut can land in a Timeout or Error answer or in a mutated body. `before_headers` and `hang` mean nothing reaches the app at all.
- Mutate steps aside when Error, Timeout or a closing Drop means its body would never be seen.
- The log tags only what the app actually got.

With capture on, Error, Timeout and Drop still read the upstream's body in the background, so the drawer shows what the upstream sent.

## Bandwidth and Offline

A Bandwidth rule slows the requests it matches down to a network. The presets are the ones in Apple's Network Link Conditioner:

| `profile` | Down | Up | Round trip |
|---|---|---|---|
| `edge` | 240 kbps | 200 kbps | 400 ms |
| `3g` | 780 kbps | 330 kbps | 100 ms |
| `4g` | 50 Mbps | 10 Mbps | 50 ms |
| `wifi` | 40 Mbps | 33 Mbps | 1 ms |
| `custom` | `down_kbps` | `up_kbps` | `latency_ms` |

The request body goes up at the upload rate, the response waits for the round trip, and its body comes down at the download rate. Streams are paced too, in small slices (about a fiftieth of a second's worth, between 256 B and 64 KiB), so a large download arrives within a percent or so of the time the rate gives. All the requests one rule slows share its rate, the way parallel requests share a phone's connection: two downloads at once each get about half. The round trip counts as delay Vulna added, on top of a Latency rule's. The log tags the request `throttled 3G` (or `throttled 256 kbps`), and the drawer shows how long the body took and the rate it came down at. Bandwidth paces whatever the other modules produce, so an injected error or a cut body comes down slowly as well. A WebSocket is slowed only until the handshake; the messages after it pass at full speed.

An Offline rule acts as if the network had gone. A request it matches never reaches the upstream: Vulna resets its connection with a TCP RST, and the app sees a reset connection (curl exits with 56, Node reports `ECONNRESET`, and Chrome `ERR_CONNECTION_RESET`). The whole connection goes, so other requests on it fail too, HTTP/2 streams included. Nothing else fires on that request, not even a Latency rule.

An Offline rule that covers every request (path `**`, no method or header, probability 100) takes the network down while it is on and Vulna is armed. New connections are reset as soon as they send their first bytes (or after a second, if they send nothing), before any request gets through, and connections already open are reset when it turns on, including idle keep-alive connections, server-sent event streams and WebSockets. The log shows each one as `- (new connection)` or `- (open connection)`, and a stream cut off this way gives the Offline rule as the reason it broke off. Turn the rule off or disarm Vulna and connections go through again. An Offline block in a playing scenario (the tunnel in `preset:subway-tunnel`, say) does the same until the block ends or the scenario stops. With a lower probability it rolls for each request instead and leaves connections alone.

## Mutate

A Mutate rule corrupts JSON responses. Each time it fires it changes about `rate` percent of the values in the body, and always at least one. For each value it picks one of the mutations you listed:

| Mutation | What happens |
|---|---|
| `null` | the value becomes `null` |
| `wrong_type` | `42` becomes `"42"`, a string becomes a number, `true` becomes `"true"`, an array becomes an object and the other way round |
| `missing_key` | the key disappears from its object |
| `empty_array` | a non-empty array becomes `[]` |
| `long_string` | a string becomes at least 10,000 characters long, and always longer than it was |
| `odd_chars` | a string gets emoji, a right-to-left override, zero-width spaces, combining marks, quotes and markup, or a NUL mixed in |

Only bodies with a JSON `content-type` (`application/json`, `text/json` or `*+json`) are touched. Everything else passes through as is, and so do bodies over 4 MiB, bodies that are not valid JSON or use an encoding Vulna can't decode (zstd), bodies that break off or are still streaming after 10 s, HEAD, 204, 206 and 304 responses, and responses that an Error or Timeout rule replaced or a Drop rule kept from the app. Nothing outside the changed values moves: key order, duplicate keys and numbers are written back exactly as the upstream sent them, only without whitespace. When a key appears twice, only the last one (the one parsers keep) is changed, and it is never removed, since that would uncover the earlier one. A gzip, deflate or br body is decoded first and sent uncompressed. A mutated response gets a new `content-length` and `cache-control: no-store`, and loses the upstream's `etag`, `last-modified`, `expires`, `age`, `trailer` and digest headers, so no cache keeps the corrupted copy. At most 500 values change per response, spread over the whole body, and changes that would make the body more than 2 MiB bigger are skipped. Documents nested more than 128 levels deep are left alone.

Without a `seed` on the rule, the changes come from the global `seed` (when set), so a run with the same requests in the same order is reproducible. With one, every response changes the same way. The order of `mutations` doesn't matter. The log tags a mutated request `mutated 3`, and the detail drawer lists the changed values by JSON pointer (`/user/name null`), the first 50 of them. If a Mutate rule matched but had nothing to change (not JSON, say), the drawer says why and the request counts as untouched.

WebSockets and server-sent events are passed through. A request is logged when its response headers go out. If the body then breaks off (the upstream closes the connection halfway, or the app stops reading), a second line says so, with how many bytes got through. An app closing a server-sent event stream is the normal way that stream ends, so it gets no second line. Run `vulna --help` for the rest of the flags, and see [Running in CI](#running-in-ci) for `vulna run`.

## Body capture

Pass `--capture` (or set `[capture] enabled = true`, or flip it in the panel) and Vulna keeps the headers and bodies of each request: what the app sent, what the upstream answered, and what the app received. It keeps the first 64 KiB of each body (`max_body_kb`) and counts the rest. When an Error, Timeout or Drop rule keeps the upstream's response from the app, Vulna still reads its body in the background, so the drawer can show both. Bodies compressed with gzip, deflate or br are decoded for display; other encodings, such as zstd, are shown as base64. Captures for all requests share a 64 MiB budget, and the oldest finished ones are dropped first when it fills up. Capture applies to requests that start after it is turned on, and like ARM it is never saved to `vulna.toml`. Captured headers include `Authorization` and cookies, and the API that serves them has no login, so keep the panel on `127.0.0.1` while capture is on.

## HAR export

"Export HAR" above the request log downloads the requests Vulna still holds in its log as a HAR 1.2 file, the format browser dev tools and HTTP debuggers import. With "Broken only" on, only the broken requests go in; the ⌘K command always exports all of them. The file is written a request at a time as it downloads. A second export waits for the first, and a download that stops reading for 30 seconds is dropped so it can't hold up the rest. From a script, `curl -o run.har localhost:8090/api/har`.

Each entry shows the request as the app sent it and the response as the app received it, with timings: `wait` is the time to the response headers, Vulna's added delay included, and `receive` is the body. With body capture on, entries also carry headers and bodies, decoded, and binary bodies as base64. A body cut at the capture limit, or still arriving when you export, says so in its `comment`, and a body Vulna decoded from gzip, deflate or br reports the saved bytes in `compression`. Without capture, the URL uses the proxy's address and there are no headers. A request that got no response has status 0 and the reason in `_error`, the way Chrome marks failed requests. What Vulna did goes in a `_vulna` field that other tools ignore: the rules that fired with their tags (and, for a rule a scenario block turned on, its `scenario` with the block's index and track), the upstream's status and timing, how the body ended and, when a module changed the response, the upstream's own response next to it. Connections an Offline rule reset as a whole are not requests, so they are only counted in the log's `comment`, which also says how many requests lost their bodies to the capture budget.

## Scenarios

A scenario changes which disturbances are on as time passes, so you can replay a bad commute or a bad deploy instead of flipping modules by hand. It lays blocks out on three tracks, `network`, `api` and `data`. Each block is on from `start_ms` for `duration_ms`, and either carries a disturbance of its own, written like a rule without `id` and `enabled`, or turns on Rack rules by id. Scenarios live in `vulna.toml` next to the rules they reference, so one file holds everything the team shares and a reference to a missing rule is caught when the file loads:

```toml
[[scenario]]
id = "ride"               # same characters as a rule id
name = "Morning commute"  # optional, shown in the panel
description = "..."       # optional, up to 500 characters
loop = true               # start over after the end, default false
length_ms = 70000         # optional; the end of the last block by default
seed = 3                  # optional, see below

[[scenario.block]]
name = "tunnel"           # optional label
track = "network"
start_ms = 30000
duration_ms = 10000
module = "offline"

[[scenario.block]]
track = "network"
start_ms = 40000
duration_ms = 20000
module = "bandwidth"
profile = "3g"
path = "/api/**"          # match and probability as on a rule; ** and 100 by default

[[scenario.block]]
track = "api"
start_ms = 0
duration_ms = 60000
rules = ["orders-500"]    # Rack rules, with their own match and parameters
```

Blocks on one track may not overlap, but blocks on different tracks can. Any module can go on any track; the tracks only lay the timeline out. A block that references rules fires them while it is on, even when they are switched off in the Rack, and a Rack rule can't be deleted or renamed while a scenario uses it. Errors name the scenario, the block (counted from 1) and the field:

```
scenario `ride`, block 2: `duration_ms` must be within 1..=86400000, got 0
```

Times go up to a day.

While a scenario plays, the blocks under the playhead come before the Rack's rules, as if they sat at the top of the list. The usual rule still holds: at most one rule per module kind fires on a request, and kinds combine. A block that fires on a request beats a Rack rule of the same kind, and the Rack's other kinds keep working. If the block doesn't match the request or its probability roll fails, a Rack rule of that kind still gets its turn. Between two active blocks of the same kind, the one on the upper track goes first. A rule that both an active block and the Rack hold rolls once, as the block's. The log names the block a disturbance came from. A block's own disturbance fires as `ride/2` (scenario and block number from 1), and a Rack rule a block turned on is logged as `orders-500 via ride/3`. In the API, each fired rule in an event's `applied` list carries a `scenario` field with the scenario, the block's index in the `block` list (from 0) and its track.

Pressing play arms Vulna if it is SAFE, since playing a scenario is asking for its disturbances. Vulna stays armed when the scenario stops or ends. Turning SAFE on pauses the scenario where it is, so arming again doesn't skip ahead, and resuming arms Vulna again. A paused scenario holds its position, and the blocks under the playhead stay on; stop it to turn them off. Without `loop`, a scenario stops at its end. You can move the playhead while it plays or while it is paused, and edit, rename or delete the scenario as it plays. An edit or a rename keeps the playhead where it was. If the edit makes the scenario end before the playhead, it starts over when it loops and stops when it doesn't. A deleted scenario stops.

Probabilities, jitter and Mutate changes in a scenario roll from its own dice. With a `seed` on the scenario, or the global `seed`, the dice start from the same place when the scenario starts, at the start of every pass when it loops, and when the playhead moves, so the same requests at the same moments get the same answers. Each pass rolls differently from the one before.

Vulna ships read-only presets. To change one, save a copy under your own id. Their ids start with `preset:`, which your own scenarios can't use.

| Preset | What happens |
|---|---|
| `preset:subway-tunnel` | 30 s of a good connection, 10 s offline, then 20 s of 3G |
| `preset:black-friday` | 20 s of slow responses, then 40 s much slower with 30% of requests answered 429 |
| `preset:bad-deploy` | 10 s of 503s while the backend restarts, then 30 s of random 502s (20%) and slow responses |
| `preset:flaky-mobile` | 3G, EDGE and a 5 s outage over a minute, with 10% of downloads cut off |
| `preset:bad-data` | 30 s in which 30% of JSON responses come back corrupted |

### Sharing a scenario

"Export TOML" (or "JSON") in the Scenarios view downloads a scenario together with the Rack rules its blocks use, as `[[rule]]` and `[[scenario]]` tables you could paste into a `vulna.toml`. Presets export the same way. "Import a file" takes such a file in either format, or a whole `vulna.toml` with one `[[scenario]]` (its other settings stay out), and adds the scenario and the rules it uses in one step. Either all of it goes in, or nothing does:

- A rule the Rack already has with the same settings is used as it is. A new one is added switched off; it fires inside its blocks either way, and turning it on in the Rack stays your choice.
- Rules in the file that the scenario doesn't use are left out.
- A preset comes in as a scenario of your own, under its id without `preset:`.
- Importing a scenario you already have, unchanged, changes nothing.
- When the scenario's id, or a rule's id, is taken by something different, the import is refused with a 409. "Import under new ids" then takes the next free ones (`ride-2`, `orders-500-2`), and the scenario's references follow. A file that isn't a scenario, or a block that uses a rule neither the file nor the Rack has, gets a 422.

```
curl -o ride.toml localhost:8090/api/scenarios/ride/export
curl -X POST localhost:8090/api/import -H 'content-type: application/json' \
  --data "$(jq -Rs '{text: .}' ride.toml)"
```

## Running in CI

`vulna run` plays a scenario with nobody at the panel, runs your tests against the proxy, and writes a report when they finish:

```
vulna run --target http://localhost:3000 --scenario preset:subway-tunnel \
  --report vulna-report.json --report vulna-report.md -- npx playwright test
```

It starts the proxy and the control API the way `vulna` does, with the same flags and the same `vulna.toml`, starts the scenario (which arms Vulna), and then runs the command after `--`. The command gets these variables on top of your environment:

| Variable | |
|---|---|
| `VULNA_PROXY_URL` | the proxy, such as `http://127.0.0.1:8080`; point the app's API URL at it |
| `VULNA_PANEL_URL` | the panel, with the control API under `/api` |
| `VULNA_FRONTEND_URL` | where Vulna serves the frontend, only with `--frontend` |

The addresses use `127.0.0.1` (or `[::1]`) rather than `localhost`, so a client that tries IPv6 first can't miss them, and a listener on `0.0.0.0` is given as loopback. `-p 0 --panel-port 0` lets the system pick free ports, for jobs that share a machine.

When the command exits, Vulna stops and exits with the command's code. `--scenario` can be left out when there is a command or a `--duration`; only the Rack's rules apply then, as `vulna.toml` and `--arm` set them. The scenario plays once whatever its own `loop` says, unless you pass `--loop`. If it ends before the command does, the proxy keeps going with the Rack's rules until the command is done. `--duration 90s` stops the scenario after 90 seconds (`ms`, `s`, `m` and `h` work).

Without a command, Vulna plays the scenario to its end and exits (or when it is stopped through the control API). With `--duration` it runs that long, even past the scenario's end, and with `--loop` and no duration it runs until it is stopped. This is for running Vulna in the background while something else sends the traffic. Before you send any, wait for the line Vulna prints on stderr once everything listens and the scenario plays:

```
vulna: ready, playing preset:bad-deploy, proxy http://127.0.0.1:8080, panel http://127.0.0.1:8090
```

Or pass `--ready-file PATH`. Vulna writes that file at the same moment, in one go, so if it exists it can be read. It holds `proxy_url`, `panel_url`, `frontend_url` (or `null`) and `pid`. A ready file left over from an earlier run is deleted at start, and Vulna deletes its own when it stops.

```
vulna run -t http://localhost:3000 -s preset:bad-deploy --ready-file vulna-ready.json -r report.json &
until [ -f vulna-ready.json ]; do sleep 0.2; done
npm test
wait   # for the scenario to end and the report
```

A run never writes `vulna.toml`. A test that switches a rule on through the control API changes the running proxy, and the checkout stays as it was. `--seed` makes runs repeatable: with the same requests at the same moments, probabilities, jitter and mutations come out the same (see [Scenarios](#scenarios)).

### Stopping a run

Ctrl-C, SIGTERM or SIGHUP (the terminal closing) stops the run. The command runs in a process group of its own, and Vulna passes the signal on to the whole group, so a dev server or a browser the tests started stops too. Once the command exits, whatever it left in the group gets SIGTERM, since a shell's background jobs ignore Ctrl-C. Whatever still runs after `--grace` (10 s by default) gets SIGKILL, and a second Ctrl-C or SIGTERM sends it at once. Then Vulna writes the report and exits. When the command exits on its own and leaves processes behind in its group, they get SIGTERM, and SIGKILL after the grace period. Since the command's group isn't the terminal's, Ctrl-C reaches it only through Vulna, and it can't use the terminal for input: when Vulna's stdin is a terminal, the command's stdin is empty instead, so pass `--yes` to `npx` and the like. Vulna's banner, its request log and its own lines go to stderr, so the command's stdout stays its own.

### Exit codes

| Code | When |
|---|---|
| 0 | the command exited with 0, or the run without a command ended, and every `--expect` check passed |
| 1 to 255 | the command's own code (126, 127 and 128 + N below are a shell's codes too) |
| 2 | the command line is wrong |
| 69 | the command passed, but an `--expect` check didn't |
| 70 | Vulna failed: a bad config, a port in use, an unknown scenario, a server that stopped, or a report it couldn't write |
| 126, 127 | the command couldn't be started, or wasn't found |
| 128 + N | the command was killed by signal N, or Vulna was stopped by one: 129 for SIGHUP, 130 for Ctrl-C, 143 for SIGTERM |

When more than one applies, the first in this order wins: a signal to Vulna, Vulna's own failure, the command's failure, a failed check. A command can exit with 2, 69 or 70 itself, so the report's `run.ended_by` and `run.command` say which it was. When Vulna fails before it starts serving (a bad config or a port in use), it writes no report.

### Checks

`--expect` makes the report itself pass or fail. `--expect 'scenario_fired>=1'` fails a run in which the scenario never touched a request, which usually means the app wasn't talking to the proxy at all, and `--expect 'failed<=20'` puts a ceiling on failures. Quote checks in a shell, where `<` and `>` redirect. The numbers are `requests`, `disturbed`, `failed`, `no_response`, `bodies_cut`, `mutated`, `connections_reset`, `scenario_fired` (requests and reset connections a scenario block fired on), `p50_ms`, `p95_ms` and `p99_ms`; the comparisons are `>=`, `<=`, `>`, `<`, `==` and `!=`. Each check goes into the report, and a failed one turns a passing command's 0 into 69.

### GitHub Actions

This job runs a Playwright suite on a flaky mobile network, played over and over: 3G, then EDGE, a 5 s outage, and 10% of downloads cut off. It writes the report to the job summary and keeps the report files as an artifact. Vulna isn't released yet, so the job builds it from source (without the panel, which CI doesn't need). Until the launch the repo is private, so for now the install step works only with a token that can read it. Add `--rev <commit>` to the install to pin a version, so every run tests against the same Vulna. The `vulna.toml` in your repo holds the rules and scenarios, and Playwright's `webServer` starts your app.

```yaml
name: E2E under Vulna

on: pull_request

jobs:
  e2e:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v7
      - uses: actions/setup-node@v7
        with:
          node-version: 24
      - uses: Swatinem/rust-cache@v2
      - name: Install Vulna
        run: cargo install --locked --git https://github.com/MF-DEEV/vulna vulna-cli
      - run: npm ci
      - run: npx playwright install --with-deps chromium
      - name: Tests on a flaky mobile network
        run: >
          exec vulna run --target http://localhost:3000
          --scenario preset:flaky-mobile --loop
          --expect 'scenario_fired>=1'
          --report vulna-report/report.json --report vulna-report/report.md
          --report vulna-report/junit.xml --report vulna-report/requests.har
          -- npx playwright test
      - name: Vulna report
        if: always()
        run: |
          if [ -f vulna-report/report.md ]; then
            cat vulna-report/report.md >> "$GITHUB_STEP_SUMMARY"
          fi
      - uses: actions/upload-artifact@v7
        if: always()
        with:
          name: vulna-report
          path: vulna-report/
          if-no-files-found: ignore
```

The step fails when a test fails (with the runner's own exit code), when the scenario never touched a request (69), or when Vulna itself fails (70). The report is written in each of those cases, and only a Vulna that can't start (a bad config, a port in use) leaves none, which is why the summary step checks for the file. The step `exec`s Vulna because a cancelled job signals only the step's shell. With `exec`, that shell is Vulna, which passes the signal on, so the tests and whatever they started stop too and the report is still written. With the [Playwright helper](#playwright), the tests attach to this Vulna through `VULNA_PANEL_URL` and can switch rules for a single test, and the report covers all of them. `--report vulna-report/junit.xml` gives a CI system that reads JUnit a test case for the run and each check. This repo's own CI runs the same kind of step against its [demo shop](examples/shop) and checks the report it writes.

## Session report

From the moment it starts, Vulna keeps a tally of the traffic: how many requests there were and what happened to them, by endpoint and by rule, and which scenario blocks were on when. The totals hold however long the run goes, since they don't come from the request log, which keeps only the last 5000 requests. `vulna run --report` writes the report when the run ends, and `GET /api/report` serves it at any time, as JSON or with `?format=markdown` or `?format=junit`.

`--report` takes the format from the file's extension: `.json`, `.md`, `.xml` for JUnit, or `.har` for the request log as [HAR](#har-export). For a path without one, put the format in front: `json:`, `md:`, `junit:` or `har:`. Repeat the flag to write several. Folders that don't exist yet are created.

- JSON is for scripts, and its schema is below.
- Markdown is for people and for a GitHub job summary (`cat vulna-report.md >> "$GITHUB_STEP_SUMMARY"`). It has a table of totals, the checks, the scenario timeline and the rules that fired, with the endpoints, the slowest requests and the failed ones folded away under them.
- JUnit XML is for CI systems that show test results. A `run` test case fails when the run went wrong for any reason other than a failed check (the command failed, Vulna failed or was stopped), each `--expect` check is a test case of its own, the totals are properties, and the Markdown report is the suite's output. From `/api/report` it has a single passing `session` case.
- HAR holds the last 5000 requests, with their full URLs, queries included, and the other reports name the file.

A request counts as failed when the app didn't get a whole, good answer: no response at all, a 5xx, a 4xx a module sent, or a body that broke off. A 404 from your API isn't a failure. A connection an Offline rule resets as a whole carries no request Vulna could read, so it counts in `connections_reset` and not in `failed`; `--expect 'connections_reset<=0'` catches those. A request is counted once its body ends. One still arriving when the report is made counts as it stands, and `totals.in_flight` says how many there were. Paths in the report never carry their query, which may hold tokens.

The JSON report, schema version 1 (the TypeScript type is `SessionReport` in `panel/src/bindings`):

| Field | |
|---|---|
| `report_version` | `1`. It goes up when a field changes meaning or goes away; new fields can appear without it |
| `vulna_version`, `run_id` | the version, and the `run_id` of `/api/status` that event `seq` numbers belong to |
| `started_at_ms`, `ended_at_ms` | Unix time in milliseconds. Every other time ending in `_ms` (`at_ms`, `start_ms`, `end_ms`) counts from `started_at_ms` |
| `seed` | the global seed, or `null` |
| `totals` | `requests`, `disturbed` (a module fired), `scenario_fired` (requests and reset connections a scenario block fired on), `failed`, `no_response`, `bodies_cut`, `bodies_abandoned` (the app stopped reading), `mutated`, `connections_reset` (by an Offline rule, not counted as requests), `in_flight`, `injected_ms` (delay Vulna added), `statuses` as `[{"status": 200, "count": 7}]`, and `latency` with `p50_ms`, `p95_ms`, `p99_ms` and `max_ms`, from the request to the end of its body. Percentiles are within about 2%, or a few hundredths of a millisecond for the fastest requests |
| `endpoints` | by `method` and `route`, busiest first, with `requests`, `disturbed`, `failed`, `no_response`, `statuses` and `latency`. A route is the path without its query, with numeric, UUID and long hex segments as `:id`. Past 500 routes, the rest share a row with method `*` and route `(other)` |
| `rules` | each rule that fired, most first: `rule_id`, `module`, `scenario` (the block, as in events) for a rule a scenario turned on, `fired`, and `failed` for how many of those requests failed |
| `plays` | each scenario played: `scenario`, `name`, `start_ms`, `end_ms` (`null` while it plays) and `passes` |
| `timeline` | each stretch a block was on: `scenario`, `block` (from 0), `pass` (from 0), `name`, `track`, `module` for its own disturbance or `rules` for Rack rules, `start_ms`, `end_ms` (`null` while it is on) and `fired`. The first 1000; `timeline_omitted` counts the rest |
| `slowest`, `failures` | the 10 slowest requests, and the first 50 failed ones. Each has `seq`, `at_ms`, `method`, `path`, `status` (`null` without a response), `upstream_status`, `duration_ms`, `injected_ms`, `body` (`complete`, `failed`, `abandoned` or `streaming`), `applied` as in events, and `error` |
| `run` | `null` except from `vulna run`: `scenario`, `ended_by` (`command`, `scenario` for one that played to its end, `stopped` for one stopped or deleted through the control API, `duration`, `signal` or `error`), `command` with its exit `code` or the `signal` that killed it, `checks` with `expect`, `actual` and `passed`, `exit_code`, and `har`, the HAR file's path |

## Test helpers

`packages/` holds three TypeScript packages for driving Vulna from tests. They aren't published to npm yet. They are TypeScript sources that Playwright, Bun and Node 22.18 or later run as they are, and for now they are used inside this repo's bun workspace.

- `@vulna/client` is a typed client for the control API. Its types come from the bindings the Rust types generate, so they can't drift from the API.
- `@vulna/playwright` is a Playwright fixture.
- `@vulna/detox` is a set of lifecycle hooks for Detox (or any Jest suite).

### Client

```ts
import { VulnaClient } from "@vulna/client";

const vulna = new VulnaClient(); // VULNA_PANEL_URL, or http://127.0.0.1:8090
await vulna.enableRule("orders-500");
await vulna.play("preset:subway-tunnel", { atMs: 30_000 });
await vulna.waitForBlock("tunnel");
const report = await vulna.report();
```

It has a method for each call in the [control API](#control-api) but the Device view's and the Mutate preview: ARM and capture, rules (`patchRule` changes some keys and keeps the rest), scenarios with import and export, the player, events and captured bodies, the report and HAR. Request and response types come from the bindings too. `waitForBlock` waits until a block of the playing scenario is on, by its name or index, and `waitForStop` until the scenario stops. Both follow the WebSocket feed from the moment they are called, so a short block that comes later isn't missed; call them before the block can start. An error answer throws a `VulnaError` with the HTTP status (0 when Vulna couldn't be reached) and, when the API names one, the `field` and `block` at fault.

`VulnaScope` wraps a client and remembers what it changes: the rules, scenarios it added, the player, ARM and capture. `restore()` puts all of it back. A scenario that was playing before, the one `vulna run` plays say, carries on where it would be by then, without ever stopping on the way, and one that SAFE paused plays on when ARM comes back. `startVulna({ target, config, scenario })` starts `vulna run` on free ports (`VULNA_BIN`, or `vulna` on `PATH`), waits for its ready file, and returns the addresses, a client and `stop()`. It runs until `stop()`, unless `args` has a `--duration` of its own.

### Playwright

```ts
import { expect, test } from "@vulna/playwright";

test("the catalogue shows an error on a 500", async ({ page, vulna }) => {
  await vulna.arm();
  await vulna.enableRule("catalog-500");
  await page.goto(`/?api=${encodeURIComponent(vulna.proxyUrl)}`);
  await expect(page.getByText("The server answered 500.")).toBeVisible();
});
```

The `vulna` fixture is a `VulnaScope` with `proxyUrl` and `panelUrl`, and whatever a test changes through it is put back after the test. When a test fails, the requests it made are attached to it as `vulna-requests.json`. The fixture finds Vulna in one of two ways:

- Under `vulna run -- npx playwright test`, it attaches to that Vulna through `VULNA_PANEL_URL`, and the run's report covers every test. All tests share that one Vulna, so run them with `workers: 1`.
- Otherwise it starts a Vulna for each worker from the `vulnaStart` option, such as `use: { vulnaStart: { target: "http://localhost:3000", config: "vulna.toml" } }`, so workers don't get in each other's way. `vulnaUrl` attaches to a Vulna you started yourself.

`packages/playwright/e2e` has the tests for [Halftone](examples/shop), the demo shop in `examples/shop` (`bun run test:e2e` in `packages/`).

### Detox

```ts
import { setupVulna } from "@vulna/detox";

const vulna = setupVulna(); // under `vulna run`; or setupVulna({ start: { target, config } })

beforeAll(async () => {
  await device.launchApp({ launchArgs: vulna.launchArgs() });
});

it("shows the offline banner in the tunnel", async () => {
  await vulna.play("preset:subway-tunnel", { atMs: 30_000 });
  await vulna.client.waitForBlock("tunnel");
  await expect(element(by.id("offline-banner"))).toBeVisible();
});
```

`setupVulna` registers Jest's `beforeAll`, `afterEach` and `afterAll` hooks. It attaches to Vulna (or starts one) before the file's tests, puts back what each test changed after it, and stops what it started at the end. On Android it makes the proxy's port the device's own `localhost` port (`device.reverseTcpPort`), so the app reaches the proxy at `http://localhost:<port>` as it would on the machine. An iOS Simulator shares the Mac's network and needs nothing. `launchArgs()` passes that address to the app as `vulnaProxyUrl`; the app reads it (with `react-native-launch-arguments`, say) and uses it as its API base. Jest runs these TypeScript sources through a transform, as React Native projects' `babel-jest` with `@babel/preset-typescript` does, as long as `transformIgnorePatterns` lets `@vulna` through. The helper's tests run against a real Vulna, with a stand-in for Detox's `device`; it hasn't been tried with Jest, Detox or a React Native app yet.

## Panel

Open `http://localhost:8090` while Vulna runs. The Monitor view shows:
- request rate, how many requests a module hit, p95 and recent 5xx
- a 60-second chart where every request is a stick, with the ones a module touched hatched, and a dashed line with a label wherever a playing scenario's blocks changed
- what is running: the scenario, where its playhead is and which blocks are on, or the Rack's modules
- a log you can filter and freeze
- a detail drawer with the original and delivered status, upstream time next to the delay Vulna added, the rule that fired, and, with body capture on, the body the upstream sent next to the body the app received, with changed lines marked `-` and `+`

The Rack view edits the rules live: every rule is a module with a fader, knobs, a status picker, a method and path, an on/off switch and a remove button. A Mutate module has a switch per mutation, a knob for the share of values it changes, a seed field, and "Preview on a sample", which runs the module's settings on a JSON document you can edit and shows it before and after; a seed you like can be kept on the module from there. A Drop module picks how the connection breaks, with a "cut after" field for `mid_body`, and a Timeout module has a fader for the limit and a status picker. A Bandwidth module picks a profile and shows its rates, with fields for the rates and round trip when it is `custom`. "Add module" adds a Latency, Error, Drop, Timeout, Bandwidth, Offline or Mutate module. Changes apply to the running proxy right away and are saved to the config file (unless you pass `--no-save`). If a change is refused (an invalid path, a file edited by hand, or removing a rule a scenario uses), the reason shows next to the control and the module goes back to what Vulna actually runs. The ARM switch in the top bar turns rule application on and off, and ⌘K (Ctrl K) opens a command palette for the common actions.

The Scenarios view lists your scenarios and the presets. It shows the selected one as a timeline with a row per track, a ruler and a playhead, and it has Play, Pause, Stop and a Loop switch. Play starts from the marker on the ruler; click or drag the ruler to move it, or to move the playhead while the scenario plays. Drag a block to move it, along its track or onto another, and drag its edges to change when it starts and ends. Blocks snap to a tenth of a second and never overlap: a block stops at its neighbour, or lands on the far side when dragged well past it. Blocks narrower than 40 px hide their edge handles; resize those with the keyboard or in the inspector. With the keyboard:

- Tab to a block. The arrows move it by a second (by a tenth with Alt).
- Shift with the arrows moves its end, and Shift+Alt its start.
- Up and down move it to another track.
- Delete or Backspace, pressed twice, removes it.
- The ruler takes arrows, Page Up/Down, Home and End.

The + next to a track adds a block at the playhead, and so does double-clicking an empty part of a track. Pick a block to edit it below the timeline: its name, start, length and track, and what it turns on. That is either a module, with the same controls as in the Rack, or Rack rules picked by id. Edits save as you make them, like the Rack's, and a refused edit shows its reason next to the field and marks the block `not saved`. Presets are read-only; "Save a copy to edit" makes one of your own. "Scenario settings" holds the name, the id (renaming keeps it playing), a description, an optional length and a seed. The Loop switch saves `loop` on your own scenarios, and on a preset it applies to this run only. Blocks under the playhead are hatched and say `on`.

Broken requests always carry a text tag, so nothing depends on colour. A body that broke off is tagged `body cut off` in the log even when no module fired. ⌘K also turns body capture on and off, switches a Bandwidth module to another profile, exports the log as HAR, plays, pauses, resumes and stops scenarios, and opens the scenario import. The panel works from about 400 px wide and with the keyboard alone: arrow keys move through the log, and knobs and faders take arrows, Page Up/Down, Home and End as well as dragging and the scroll wheel.

The panel is built into the binary. Build it before the release binary, or the binary serves only the API:

```
cd panel && bun install && bun run build
cargo build --release
```

For panel work, `bun run dev` in `panel/` serves it with hot reload and forwards `/api` to a running `vulna` on port 8090 (set `VULNA_PANEL_URL` for another address). The Device view's frame stays empty there, since the frontend port lets only pages on the panel's own port frame the app; Chromium, Android and the iOS Simulator work.

## Device view

The Device tab shows your app next to its traffic: the app's screen on the left, the chart and the request log on the right. Pick a request and its details open next to the screen (over it, on screens narrower than about 1360 px), so you can see what the app did with a 500 while the request is still in front of you. Esc or Close puts them away.

The screen comes from one of four places, picked above it: Frame shows the app in a frame in the panel, Chromium runs it in a browser of Vulna's own, Android mirrors a phone or an emulator, and iOS shows an iOS Simulator. All but Frame record the screen, so picking a request shows what the app looked like right after it ([Chromium](#chromium), [Android](#android) and [iOS Simulator](#ios-simulator) below).

Vulna serves your app's frontend on a port of its own, so it needs the frontend's address, its origin without a path:

```
vulna --target http://localhost:3000 --frontend http://localhost:5173
```

The app then shows up on `http://localhost:8070` and in the Device tab. `--frontend-port` moves it to another port, and `--frontend-host 0.0.0.0` lets another device open it (anyone who can reach that port can then load your dev server through it). Point the app's API calls at the proxy as usual; only those go through the rules. Requests for the frontend itself pass straight through, aren't logged, and never go offline. Two things follow from the app running on Vulna's port. An API that allows only your dev server's origin in CORS has to allow `http://localhost:8070` too. And calls the app sends to its own dev server (a Vite `server.proxy`, say) reach the API without passing through Vulna's proxy, so they show up nowhere and nothing breaks them.

On the way back, Vulna lets the panel frame the page. It drops the `X-Frame-Options` header and the `frame-ancestors` directives of the page's `Content-Security-Policy`, keeps the rest of the policy, and adds a policy of its own that allows frames only from the frontend itself and from pages on the panel's port. A redirect to the frontend's address (or to another loopback name for it, such as `127.0.0.1` for `localhost`) stays on Vulna's port. Pages the browser loads get one script tag at the start, `/__vulna/frame.js`, which tells the panel where the page is, so the address bar follows the app as it navigates. Under a policy that allows scripts by nonce, the tag carries the page's nonce. A page whose policy rules the script out still works, but the address bar doesn't follow it, and Reload then loads the last address it knew. When a page loads and doesn't report its address (it left your app, or blocks the script), the view says so. To make room for the tag, pages are requested uncompressed; scripts, styles and the app's own `fetch` calls are left alone. WebSockets, such as a dev server's hot reload, pass through.

The panel frames the app on its own host name when that reaches it: open the panel at `localhost:8090` and the app loads from `localhost:8070`, at `127.0.0.1:8090` it loads from `127.0.0.1:8070`. Ports don't count towards a site, so the panel and the app are the same site, and cookies the app sets, `SameSite=Strict` ones included, behave as they do when you open the app directly. Browsers don't keep cookies apart by port, so the app also shares them with your dev server on the same host name. Local storage is kept per port, though, so the app at `localhost:8070` doesn't see what it stored at `localhost:5173`. The frame is sandboxed without top-level navigation, so frame-busting scripts can't take over the panel. A panel opened from another device can't reach a frontend that listens on `127.0.0.1` only; the view says so.

Above the screen you pick a size (Phone 390 × 844, Tablet 820 × 1180, Laptop 1280 × 800, or Fill for the whole area), rotate it, and see how far it is scaled down to fit. The page gets the size you pick as its viewport, so its media queries see a phone. It is still your browser, though, with its user agent, pixel density and mouse. The address bar takes a path on your app; a full URL keeps only its path. Reload loads the page again, and "Open in a tab" opens it outside the panel. The size choice is remembered in this browser.

### Chromium

Pick Chromium above the screen and Vulna runs the app in a headless Chromium of its own, driven over the DevTools protocol, and streams its screen to the panel. It launches the one you name with `--chromium` (or `[device] chromium`), which has to exist, or else the newest Chromium Playwright downloaded: `npx playwright install chromium` puts one in Playwright's cache (`~/Library/Caches/ms-playwright` on macOS, `~/.cache/ms-playwright` on Linux, or `PLAYWRIGHT_BROWSERS_PATH`), and a full Chromium is preferred over the headless shell. Each start gets a fresh profile in a temporary directory, removed when the browser stops, so your own browser profile is never touched. "Start Chromium" opens the frontend Vulna serves, or a blank page without one. The address bar takes any `http` or `https` address, but only the frontend's port goes through Vulna; another address loads straight from wherever it lives, while the app's API calls still go wherever the app sends them.

The screen behaves like the device you pick: Phone and Tablet give the page a mobile user agent, a dense screen and touch input, so a click or a drag on the screen reaches the app as a finger. Laptop and Fill are a desktop with a mouse. Clicks, drags, the wheel and the keyboard go to the app while the screen has focus. Tab and ⌘K stay with the panel, so the keyboard can always leave the screen, and the app never sees Tab: reach its fields with the pointer. Alerts, confirms and prompts the page opens are accepted right away, since a dialog would otherwise hold every click.

Vulna records every frame the browser paints, with the time it was painted, and keeps the last 128 MiB of them. A frame has at most about 1.4 million pixels, so a phone records at twice its CSS size and a big desktop window at less. The bar under the screen scrubs through the recording in tenths of a second, steps a frame at a time, and marks each broken request. Pick a request in the log or on the chart and the screen jumps to what the app showed 0.6 s after the response arrived. A picked request also shows that frame in its details, on the Monitor too, as long as the recording covers it. "Live" goes back to the live screen. The recording stays after the browser stops, until Vulna does. If the page crashes, the view says so, and Reload brings it back.

Switch on "Screenshot when a module fires" (or start with `--screenshots`) and Vulna keeps the screen as it stood 0.6 s after every request a module fired on, at most one a second, up to 300 of them or 64 MiB. "Screenshots" shows them as a gallery of what the user saw at each 500, timeout or mangled response. Picking one shows its request and that moment in the recording. Like body capture, the switch is never saved to `vulna.toml`.

### Android

Pick Android above the screen to mirror an Android phone or emulator. Vulna does what scrcpy does, without scrcpy's window: it pushes the `scrcpy-server` that comes with scrcpy to the device, reads the screen as H.264 and sends touches and keys back. It needs adb and scrcpy (`brew install scrcpy` and `brew install --cask android-platform-tools` on macOS). `--adb` and `--scrcpy-server` (or `[device] adb` and `scrcpy_server`) name them; otherwise Vulna looks for adb in the Android SDK (`ANDROID_HOME`, `ANDROID_SDK_ROOT`, `~/Library/Android/sdk`, `~/Android/Sdk`) and then on `PATH`, and for the server in `SCRCPY_SERVER_PATH`, next to the `scrcpy` on `PATH`, and then in Homebrew's and the usual `share/scrcpy` folders. The server has to come from scrcpy 4 or later, and Vulna has to know its version, since the server refuses a client that names another: it reads it from a release file name (`scrcpy-server-v5.0.1`), or else asks the `scrcpy` next to the server, or the one on `PATH`. A phone needs USB debugging on.

The view lists the devices adb sees; pick one and press Mirror. Vulna gives the device the proxy's and the frontend's ports as its own `localhost` (an adb reverse), so the app on the device calls `http://localhost:8080` the way it does on your machine, and Mirror opens the frontend in the device's browser. Clicks and drags on the screen are a finger, the wheel scrolls, keys type into the device (shortcuts are sent as key presses, and ⌘ counts as Ctrl, so ⌘A selects all as it would on a Mac), and Back is the device's Back button. Text with accents or emoji goes through the device's clipboard and is pasted, since scrcpy can only type ASCII. The address bar opens an address in the device's browser, in the tab it opened before; it doesn't follow the device's own navigation. The device keeps its own screen size, so the size buttons are gone here.

Android's recording is a second one, next to Chromium's, with its own 128 MiB: the H.264 the device sends, with the time each frame arrived, and a key frame every second. A request is shown from the recording of the device last used, or another one when that recorded nothing. Vulna can't decode H.264 itself: a moment of the recording, and each screenshot, is a short clip from the key frame before it, which the panel decodes with the browser's video decoder. That's WebCodecs, which recent Chrome, Edge, Safari and Firefox have on a secure page only: open the panel on `localhost` (or `127.0.0.1`) to watch an Android device, not on a network address. Seeking from a request, the gallery and the frame in the request's details work as they do for Chromium. Stop (or quitting Vulna, or a mirror that fails to start) stops the server on the device and removes the port forwards and reverses; the server deletes its copy from the device as it starts.

### iOS Simulator

Pick iOS above the screen to show an iOS Simulator. It needs a Mac with Xcode: Vulna uses the `simctl` of the Xcode that `xcode-select` picks (or `DEVELOPER_DIR` names) and macOS's `sips`, so there is nothing else to install. The command line tools alone don't have `simctl`. The view lists the simulators `simctl` knows, booted ones first; pick one and press Mirror. A simulator that isn't running is booted without its window, and shut down again when you stop it, when Vulna quits, or when the start fails or is cancelled. One that was already running is left running. Mirror opens the frontend in the simulator's Safari. The simulator shares the Mac's network, so the app on it reaches the proxy and the frontend at `localhost` with no setup. The address bar opens an address in Safari, and Reload opens the last one again.

The iOS screen is view-only, since Apple's tools have no way to send a simulator taps or keys. Use the app in the Simulator app (`open -a Simulator` shows the simulator's window) and the panel follows it. Vulna takes screenshots one after another with `simctl io screenshot`, about three a second, shrinks them to 1310 pixels on the longest side (602 × 1310 for an iPhone 17) and records them as JPEG frames, in a recording of their own next to Chromium's and Android's. Seeking from a request, the gallery and the frame in the request's details work as they do for Chromium, and the panel needs no video decoder. A screenshot shows the screen as it was about halfway through the call, so each frame is timed at the middle of it. A change on the screen reaches the recording 0.1 to 0.5 s after it happens; a screen that lasts less than about a third of a second can fall between two screenshots and be missed.

The recording, the screenshots and the devices are served by the control API, which has no login. Anyone who can reach it can watch the screen, including what is typed into the app, point the browser at any `http` or `https` address the machine running Vulna can reach, and, while an Android device is mirrored, use the whole device: other apps and notifications included. While an iOS Simulator is shown, they can see its whole screen. Keep the panel on `127.0.0.1` unless you trust the network.

## Control API

The control API runs next to the proxy, on `http://localhost:8090/api` by default, on the same port as the panel.

| Method | Path | |
|---|---|---|
| GET | `/api/status` | version, ARM and capture state, proxy and upstream addresses, the frontend for the Device view, where edits are saved, the player, the Device view's device |
| PUT | `/api/arm` | `{"armed": true}` or `false` |
| GET, POST, PUT | `/api/rules` | list rules, add one (same fields as `[[rule]]`, as JSON), replace the whole list to reorder |
| GET, PUT, DELETE | `/api/rules/{id}` | read, replace (the body may rename it), delete |
| GET, POST | `/api/scenarios` | list your scenarios, add one (same fields as `[[scenario]]`, with blocks under `block`, as JSON) |
| GET, PUT, DELETE | `/api/scenarios/{id}` | read (presets too), replace (the body may rename it), delete; presets answer 409 to PUT and DELETE |
| GET | `/api/scenarios/{id}/export?format=toml` | the scenario (a preset too) and the Rack rules it uses, as a file to download; `format=json` for JSON |
| POST | `/api/import` | `{"text": "<file>", "rename": true}`: adds a scenario file and the rules it uses, all or nothing, and answers with what it added (`rename` is optional) |
| GET | `/api/presets` | the built-in scenarios |
| GET | `/api/playback` | the player: `state` (`stopped`, `playing` or `paused`), `scenario`, `position_ms`, `length_ms`, `loop`, `iteration`, the `active` blocks and `at_ms`, the time the position was read |
| POST | `/api/playback/start` | `{"scenario": "ride", "at_ms": 0, "loop": true}` (`at_ms` and `loop` are optional; `loop` applies to this run only) |
| POST | `/api/playback/pause`, `/resume`, `/stop` | no body |
| POST | `/api/playback/seek` | `{"at_ms": 12000}`, within the current pass |
| POST | `/api/playback/loop` | `{"loop": false}`, for this run |
| GET | `/api/events?limit=N&after=SEQ` | the newest requests, oldest first; with `after`, the next page after that `seq` (every event carries one) |
| GET | `/api/events/{seq}/body?run=RUN_ID` | captured headers and bodies of one request, decoded for display; 404 when there are none. `run` is optional: pass the `run_id` from `/api/status` to get a 404 instead of another request's bodies after Vulna restarted |
| PUT | `/api/capture` | `{"enabled": true}` or `false` |
| GET | `/api/har?broken=true` | the requests in the log as a HAR 1.2 file to download; `broken=true` keeps only the ones a module fired on or whose body broke off |
| GET | `/api/device` | the Device view's device: which one (`source`: `chromium`, `android` or `ios`), its state, page and screen size, whose recording is served (`recorded`) and its span, the screenshot count, the Chromium, adb and scrcpy server found, with the Android device mirrored, and whether iOS Simulators can be shown (`ios.available`), with the one shown |
| POST, DELETE | `/api/device/browser` | `{"viewport": {"width": 390, "height": 844, "scale": 3, "mobile": true}, "url": "http://localhost:8070/"}` starts Chromium and answers once it runs (`url` is optional); DELETE stops whichever device runs, or cancels a start |
| POST, DELETE | `/api/device/android` | `{"serial": "emulator-5554", "url": "http://localhost:8070/"}` mirrors an Android device (both optional: the only device connected, and no page) and answers once it streams; DELETE stops whichever device runs |
| GET | `/api/device/android/devices` | the devices adb sees: `serial`, `state` (`device` when ready) and `model` |
| POST, DELETE | `/api/device/ios` | `{"udid": "80932C3F-...", "url": "http://localhost:8070/"}` shows an iOS Simulator, booting it if it isn't running (both optional: the booted simulator, or the only one, and no page), and answers once its screen comes; DELETE stops whichever device runs |
| GET | `/api/device/ios/devices` | the iOS Simulators `simctl` knows, booted ones first: `udid`, `name`, `runtime` (such as `iOS 26.5`) and `state` |
| POST | `/api/device/command` | input and navigation: `{"type": "navigate", "url": "..."}`, `reload`, `back`, `forward`, `viewport`, `mouse` and `key` |
| GET | `/api/device/frame?at=MS&pick=at` | the recorded frame shown at Unix time `MS` (`pick=prev` or `next` steps), with its time in `x-vulna-frame-at`: a JPEG from Chromium or an iOS Simulator, or from Android a clip (`application/x-vulna-clip`: the codec, the size, the SPS and PPS, and the H.264 frames from the last key frame up to that moment; `encode_clip` in `crates/vulna-device/src/video.rs` has the layout); 404 when nothing was recorded then |
| GET, PUT | `/api/device/screenshots` | list the screenshots; `{"enabled": true}` switches them on |
| GET | `/api/device/screenshots/{id}?run=RUN_ID` | one screenshot: a JPEG from Chromium or an iOS Simulator, a clip from Android; `run` is optional, as for request bodies |
| GET | `/api/device/stream` | WebSocket: the live screen as binary messages, each a kind byte and the time (a little-endian `u64` of Unix milliseconds), then a JPEG (kind 0, Chromium or an iOS Simulator), or the H.264 configuration (kind 1: width and height as little-endian `u32`, the codec string as a length byte and ASCII, then the SPS and PPS) or a frame (kind 2: a byte that is 1 for a key frame, then the H.264) from Android. A viewer that joins, or falls behind, first gets the configuration and the frames since the last key frame; commands go the other way as text, and a command that fails comes back as `{"error": "..."}` |
| GET | `/api/report?format=json` | the [session report](#session-report) so far: `json` (the default), `markdown` (or `md`) or `junit` (or `xml`) |
| POST | `/api/mutate/preview` | `{"mutations": [...], "rate": 20, "seed": 7, "body": "<JSON text>"}`: the document mutated as a Mutate rule with those settings would, with the changes and the seed used (`seed` is optional) |
| GET | `/api/ws` | WebSocket feed: a `hello` snapshot, then `event`, `body` (the body of a captured request ended, or a body broke off), `rules`, `scenarios`, `playback`, `armed`, `capture`, `device` and `screenshot` messages; a client that falls behind gets `lagged` followed by a fresh `hello` |

The device calls answer 409 when there is no Chromium (or no adb and scrcpy, or no Xcode for an iOS Simulator), when a device is already running or starting (or none is, for a command), and when a start is cancelled; 422 for a viewport out of range (or any viewport for an Android device), an address that isn't `http` or `https`, no Android device connected (or several, and no serial), no iOS Simulator (or several, with none or more than one booted, and no UDID) or an unknown UDID, any command but `navigate` and `reload` for an iOS Simulator, and `reload` before it has opened an address; and 502 when Chromium or the Android device fails to start (an unknown serial, say) or doesn't answer, or when an iOS Simulator doesn't boot or its screen can't be read.

The playback calls answer with the player's new state. An unknown scenario gets a 404, a position past the end or a scenario with nothing to play a 422, and pause, resume, seek or loop with nothing loaded a 409. `active` holds block indices from 0. Between `playback` messages, which come when the player starts, stops, pauses, moves or crosses a block boundary, a client moves the playhead on by itself.

```
curl -X PUT localhost:8090/api/arm -H 'content-type: application/json' -d '{"armed":true}'
curl -X POST localhost:8090/api/rules -H 'content-type: application/json' \
  -d '{"id":"slow-feed","module":"latency","path":"/api/feed","delay_ms":800}'
curl -X POST localhost:8090/api/playback/start -H 'content-type: application/json' \
  -d '{"scenario":"preset:subway-tunnel"}'
```

A rule or scenario change is checked first, then written to `vulna.toml`, and only then applied to the running proxy. If any step fails, nothing changes. Saving touches only the `[[rule]]` and `[[scenario]]` tables, and writes the scenarios after the rules. Comments and other sections stay as they are, and so do rules and scenarios you didn't change, comments included. A rule or scenario you edit is rewritten but keeps the comment above it. If the rules or scenarios in the file were changed by hand while Vulna was running, the edit is refused with a 409 rather than overwriting them; restart Vulna to load the file. Without a config file, the first edit creates `./vulna.toml`. Pass `--no-save` to keep edits in memory. The ARM switch is never saved.

Rule ids may use letters, digits, `-`, `_`, `.` and `:`, up to 64 characters.

Errors come back as `{"error": "..."}`. When a rule or scenario is refused because of one key (a value out of range, an id that is taken), the body also names that key in `field`, as `vulna.toml` spells it (`duration_ms`, `status`, `id`). For a scenario block it also gives the block's index, counted from 0, in `block`. A request body that isn't valid JSON for the endpoint, such as an unknown key, gets the message only:

```json
{"error": "scenario `ride`, block 2: status must be within 400..=599, got 302", "field": "status", "block": 1}
```

The API has no authentication. It only answers requests whose `Host` is `localhost` or an IP address, and it rejects requests with a non-local `Origin`, so a web page open in your browser can't drive it. It listens on `127.0.0.1` unless you pass `--panel-host` or set `[panel] listen`. `--host` only moves the proxy, and `--frontend-host` the frontend.

The TypeScript types for the API are generated from the Rust types into `panel/src/bindings` whenever `cargo test` runs. Commit them with the Rust change; CI fails when they are out of date.

## Status

Early development. Nothing is released yet, and the CLI, config format and API will change without notice. See [docs/PLAN.md](docs/PLAN.md) for the plan and roadmap, and [docs/mockup/index.html](docs/mockup/index.html) for a static mockup of the panel layout.

## Development

The Rust workspace lives in `crates/`, the panel (SolidJS, managed with bun) in `panel/`, the test helpers (a bun workspace) in `packages/`, and the demo shop in `examples/shop`.

```
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test

cd panel
bun install
bun run typecheck && bun run lint && bun run format:check && bun run test && bun run build

cd ../packages
bun install
bun run typecheck && bun run lint && bun run format:check && bun run test && bun run test:e2e

cd ../examples/shop
bun install
bun run typecheck && bun run lint && bun run format:check && bun run test
```

The packages' tests run the debug binary (`cargo build` first), or the one `VULNA_BIN` names. The end-to-end tests use Playwright's Chromium (`bunx playwright install chromium`), or the browser `PLAYWRIGHT_CHROMIUM_PATH` names.

## License

Licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE))
- MIT license ([LICENSE-MIT](LICENSE-MIT))

at your option.

Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in the work by you, as defined in the Apache-2.0 license, shall be dual licensed as above, without any additional terms or conditions.
