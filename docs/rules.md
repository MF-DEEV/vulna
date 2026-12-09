# Rules and modules

A rule says which requests to break and how. Each rule has an id, a way of matching requests, a probability and one module: Latency, Error, Drop, Timeout, Bandwidth, Offline or Mutate. Rules live in `vulna.toml` as `[[rule]]` tables, in the panel's Rack, and in the [control API](control-api.md). All three are the same list.

Vulna starts SAFE and passes traffic through untouched. Arm it (the ARM switch in the panel, `--arm`, or `armed = true` in `vulna.toml`) and the rules that are switched on start to fire.

```toml
[[rule]]
id = "slow-feed"
module = "latency"
method = "GET"
path = "/api/feed"
delay_ms = 1200
jitter_ms = 300
```

## Matching

Every rule takes these keys, whatever its module:

| Key | Default | |
|---|---|---|
| `id` | required | letters, digits, `-`, `_`, `.` and `:`, up to 64 characters, but not `.` or `..` |
| `module` | required | `latency`, `error`, `drop`, `timeout`, `bandwidth`, `offline` or `mutate` |
| `enabled` | `true` | switched off, a rule never fires on its own (a [scenario](scenarios.md) block can still turn it on) |
| `method` | any | `GET`, `POST` and so on |
| `path` | `**` | a glob over the path, without the query. `*` stays within one segment, `**` crosses segments |
| `header` | none | `{ name = "x-beta", value = "1" }`, or just a `name` to match any value |
| `probability` | `100` | percent of the matching requests the rule fires on |

A path such as `/api/orders/*` matches `/api/orders/7` but not `/api/orders/7/items`, and `/api/orders/**` matches both. Each rule rolls its own probability. Set `seed` at the top of `vulna.toml` (or pass `--seed`) and the rolls, jitter and Mutate changes come out the same on every run with the same requests in the same order.

Rules without a `method` leave CORS preflights alone (an `OPTIONS` request with an `Origin` and an `Access-Control-Request-Method`), so a browser app sees the status you injected instead of a CORS failure.

## How rules combine

At most one rule of each module type fires on a request: the first one in the list that matches and wins its roll. Rules of different types combine, so a request can be both slow and failing:

- Timeout's answer replaces Error's.
- Latency adds its delay on top of Drop or Timeout, and a Timeout's wait still happens before a Drop closes or holds the connection.
- Drop applies to whatever comes back from below. A `mid_body` cut can land in a Timeout or Error answer or in a mutated body. `before_headers` and `hang` mean nothing reaches the app at all.
- Mutate steps aside when Error, Timeout or a Drop that closes or holds the connection means its body would never be seen.
- Bandwidth paces whatever the other modules produce, so an injected error or a cut body comes down slowly too.
- Offline beats everything: nothing else fires on a request it resets.

The log tags only what the app actually got.

Error, Timeout and Drop still send the request to the upstream first, so it looks like an answer that got lost on its way back, and the log shows what the upstream said next to what the app got. A POST that gets an injected 502 has still reached your API.

## Latency

Holds the response for `delay_ms`, plus or minus up to `jitter_ms`.

| Key | Default | |
|---|---|---|
| `delay_ms` | required | up to 3,600,000 (an hour) |
| `jitter_ms` | `0` | up to an hour |

The log tags the request `+1200ms`.

## Error

Replaces the response with an error status.

| Key | Default | |
|---|---|---|
| `status` | required | any 4xx or 5xx |
| `body` | a small JSON error | the body to send instead, such as `'{"error":"boom"}'` |

The upstream's CORS headers are kept on the injected answer. The log tags the request with the status, such as `500`, and shows the upstream's own status next to it.

## Drop

Breaks the connection instead of the response.

| Key | Default | |
|---|---|---|
| `mode` | `before_headers` | `before_headers`, `mid_body` or `hang` |
| `after_bytes` | halfway | `mid_body` only: how many body bytes get through |

- `before_headers` closes the connection without writing anything. curl reports "empty reply from server", Node "socket hang up", and a browser a network error. Clients retry a request whose reused keep-alive connection closes without a reply (curl and browsers do it even for POST), so the upstream can see such a request twice, and with a `probability` below 100 the retry may get through.
- `mid_body` sends the headers and part of the body, then closes the connection. With a `content-length`, the cut comes halfway (or after `after_bytes`, and always at least one byte short), so the app gets a body shorter than it was promised. Without one, every byte goes out (up to `after_bytes`, if set) but the end of the chunked body never does. The log tags it `cut after N B` when the body had a length, `cut by N B` for a chunked body with `after_bytes`, and `cut before the end` for a chunked body without it. An endless stream (server-sent events, say) is only cut with `after_bytes`. Vulna waits a second after the last byte before it cuts, so the connection can write it out, and a client that reads more slowly than that may get fewer bytes than the log says were sent. A response with no body (HEAD, 204, 304), or a body of unknown length to an HTTP/1.0 client, is closed before the headers instead, since a cut couldn't be seen there.
- `hang` keeps the connection open and never answers. The request shows up in the log as soon as Vulna starts holding it, and the app waits until it gives up. Vulna lets go after 10 minutes, or when it shuts down.

Over HTTP/2 (h2c), closing and cutting reset only that request's stream, and the connection carries on.

## Timeout

Gives up `after_ms` after the request arrived and answers `status`, which is what a gateway in front of a slow backend does.

| Key | Default | |
|---|---|---|
| `after_ms` | required | 1 to 3,600,000 |
| `status` | `504` | any 4xx or 5xx |

The answer is a small JSON error that follows the status, `{"error":"Gateway Timeout","status":504}` by default, with `cache-control: no-store`. If the upstream answers in time, its response is held until the limit and then replaced, and the log shows what it answered. If it doesn't, Vulna stops waiting for it and lets that request go. The answer keeps the upstream's CORS headers; when there are none (the upstream never answered, or couldn't be reached), it allows the request's `Origin`, credentials included, so a browser app sees the status and not a CORS error.

## Bandwidth

Slows the requests it matches down to a network. The presets are the ones in Apple's Network Link Conditioner:

| `profile` | Down | Up | Round trip |
|---|---|---|---|
| `edge` | 240 kbps | 200 kbps | 400 ms |
| `3g` (the default) | 780 kbps | 330 kbps | 100 ms |
| `4g` | 50 Mbps | 10 Mbps | 50 ms |
| `wifi` | 40 Mbps | 33 Mbps | 1 ms |
| `custom` | `down_kbps` | `up_kbps` | `latency_ms` |

For `custom`, `down_kbps` is required, `up_kbps` defaults to `down_kbps`, and `latency_ms` to none. Rates go up to 10,000,000 kbps.

```toml
[[rule]]
id = "hotel-wifi"
module = "bandwidth"
profile = "custom"
down_kbps = 256
up_kbps = 64
latency_ms = 300
```

The request body goes up at the upload rate, the response waits for the round trip, and its body comes down at the download rate. Streams are paced too, in small slices (about a fiftieth of a second's worth, between 256 B and 64 KiB), so a large download arrives within a percent or so of the time the rate gives. All the requests one rule slows share its rate, the way parallel requests share a phone's connection: two downloads at once get about half each. The round trip counts as delay Vulna added, on top of a Latency rule's. The log tags the request `throttled 3G` (or `throttled 256 kbps`), and the panel's drawer shows how long the body took and the rate it came down at. A WebSocket is slowed only until the handshake; the messages after it pass at full speed.

## Offline

Acts as if the network had gone. A request it matches never reaches the upstream: Vulna resets its connection with a TCP RST. curl exits with 56, Node reports `ECONNRESET`, and Chrome `ERR_CONNECTION_RESET`. The whole connection goes, so other requests on it fail too, HTTP/2 streams included.

```toml
[[rule]]
id = "airplane-mode"
module = "offline"
enabled = false
```

An Offline rule that covers every request (path `**`, no method or header, probability 100) takes the network down while it is on and Vulna is armed:

- New connections are reset as soon as they send their first bytes (or after a second, if they send nothing), before any request gets through.
- Connections already open are reset when the rule turns on, including idle keep-alive connections, server-sent event streams and WebSockets.
- The log shows each one as `- (new connection)` or `- (open connection)`, and a stream cut off this way names the Offline rule as the reason.

Turn the rule off or disarm Vulna and connections go through again. An Offline block in a playing scenario (the tunnel in `preset:subway-tunnel`, say) does the same until the block ends or the scenario stops. With a lower probability, an Offline rule rolls for each request instead and leaves connections alone.

## Mutate

Corrupts JSON responses. Each time it fires, it changes about `rate` percent of the values in the body, and always at least one.

| Key | Default | |
|---|---|---|
| `mutations` | all six | which changes to pick from, below |
| `rate` | `10` | percent of the values in a body |
| `seed` | none | change every response the same way |

| Mutation | What happens |
|---|---|
| `null` | the value becomes `null` |
| `wrong_type` | `42` becomes `"42"`, a string becomes a number, `true` becomes `"true"`, an array becomes an object and the other way round |
| `missing_key` | the key disappears from its object |
| `empty_array` | a non-empty array becomes `[]` |
| `long_string` | a string becomes at least 10,000 characters long, and always longer than it was |
| `odd_chars` | a string gets emoji, a right-to-left override, zero-width spaces, combining marks, quotes and markup, or a NUL mixed in |

```toml
[[rule]]
id = "profile-junk"
module = "mutate"
path = "/api/user/*"
probability = 50
mutations = ["null", "wrong_type", "missing_key"]
rate = 20
```

Only bodies with a JSON `content-type` (`application/json`, `text/json` or `*+json`) are touched. These pass through as they are:

- Bodies over 4 MiB, bodies that aren't valid JSON, and bodies in an encoding Vulna can't decode (zstd)
- Bodies that break off, or are still streaming after 10 s
- HEAD, 204, 206 and 304 responses
- Responses that an Error or Timeout rule replaced, or that a Drop rule kept from the app

Nothing outside the changed values moves: key order, duplicate keys and numbers are written back exactly as the upstream sent them, only without whitespace. When a key appears twice, only the last one (the one parsers keep) is changed, and it is never removed, since that would uncover the earlier one. A gzip, deflate or br body is decoded first and sent uncompressed. A mutated response gets a new `content-length` and `cache-control: no-store`, and loses the upstream's `etag`, `last-modified`, `expires`, `age`, `trailer` and digest headers, so no cache keeps the corrupted copy. At most 500 values change per response, spread over the whole body, and changes that would make the body more than 2 MiB bigger are skipped. Documents nested more than 128 levels deep are left alone.

Without a `seed` on the rule, the changes come from the global `seed` (when there is one). With one, every response changes the same way. The order of `mutations` doesn't matter. The log tags a mutated request `mutated 3`, and the drawer lists the changed values by JSON pointer (`/user/name null`), the first 50 of them. If a Mutate rule matched but had nothing to change (not JSON, say), the drawer says why and the request counts as untouched.

The Rack's "Preview on a sample" runs a Mutate module's settings on a JSON document you can edit, so you can find a seed you like before you keep it.

## Streams and WebSockets

WebSockets and server-sent events pass through. A request is logged when its response headers go out. If the body then breaks off (the upstream closes the connection halfway, or the app stops reading), a second line in the log says so, with how many bytes got through. An app closing a server-sent event stream is the normal way that stream ends, so it gets no second line.
