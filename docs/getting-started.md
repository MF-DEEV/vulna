# Getting started

Vulna is a proxy you put between your app and its API. Your app talks to Vulna, Vulna talks to the API, and on the way it can slow requests down, fail them, cut them off or mangle what comes back.

## Install

Vulna runs on macOS and Linux.

Download the archive for your machine from the [latest release](https://github.com/MF-DEEV/vulna/releases/latest):

| Machine             | Archive                                       |
| ------------------- | --------------------------------------------- |
| Mac, Apple silicon  | `vulna-0.1.0-aarch64-apple-darwin.tar.gz`      |
| Mac, Intel          | `vulna-0.1.0-x86_64-apple-darwin.tar.gz`       |
| Linux, x86_64       | `vulna-0.1.0-x86_64-unknown-linux-gnu.tar.gz`  |
| Linux, arm64        | `vulna-0.1.0-aarch64-unknown-linux-gnu.tar.gz` |

Then unpack it and put the binary on your `PATH`, for example on an Apple silicon Mac:

```
tar xzf vulna-0.1.0-aarch64-apple-darwin.tar.gz
sudo mkdir -p /usr/local/bin
sudo install vulna-0.1.0-aarch64-apple-darwin/vulna /usr/local/bin/
```

The macOS binary isn't notarized. If you downloaded it with a browser, macOS blocks it until you run `sudo xattr -d com.apple.quarantine /usr/local/bin/vulna`.

You can also build it from source. You need [Rust](https://rustup.rs) 1.88 or later and [Bun](https://bun.sh) 1.3 or later, for the panel.

```
git clone https://github.com/MF-DEEV/vulna
cd vulna
cd panel && bun install && bun run build && cd ..
cargo install --locked --path crates/vulna-cli
```

That puts `vulna` in `~/.cargo/bin`. Build the panel first: the binary embeds it, and one built without it serves only the API.

## Try it without an app

```
vulna --demo
```

Vulna starts with a small app of its own: a JSON API and a page that calls it through the proxy, with about a request a second of its own so the panel has traffic straight away. Open the panel at `http://localhost:8090` and a tour starts. It walks you through arming Vulna, switching a rule on, opening a broken request, the Device view, a scenario and CI, and can do the hands-on steps for you. The demo comes with six rules, all off:

| Rule         | What it does                         | What the demo app shows               |
| ------------ | ------------------------------------ | ------------------------------------- |
| `slow-items` | 1.8 s (±0.4 s) on the item list      | skeletons, then the items             |
| `items-500`  | 500 on the item list                 | "The API answered 500" with Try again |
| `item-hang`  | an item that never answers           | "No answer after 8 s"                 |
| `orders-503` | 503 on half the orders               | the order fails                       |
| `images-404` | 404 on 40% of the images             | "Image missing" in their place        |
| `stats-junk` | nulls and wrong types in the numbers | `n/a` where a number should be        |

Nothing is read from or saved to `vulna.toml`, and `--demo` can't be combined with `--target`, `--frontend` or `--config`. The tour starts again from ⌘K "Start the tour".

## Run it in front of your API

Say your API runs on `http://localhost:3000`:

```
vulna --target http://localhost:3000
```

It prints where everything is (and, below this, the Device view's tools it found):

```
vulna 0.1.0
  proxy     http://localhost:8080
  panel     http://localhost:8090
  upstream  / -> http://localhost:3000 (target)
  saving    edits to vulna.toml
  rules     0 loaded, SAFE, traffic untouched (arm in the panel or pass --arm)
```

Point your app's API URL at the proxy, `http://localhost:8080`, and use the app. Every request shows up in the terminal:

```
11:55:55.917  GET     200     <1ms  /api/feed
```

Nothing breaks yet. Vulna starts SAFE, and there are no rules.

## Break something

Open the panel at `http://localhost:8090`.

1. Go to Rack, press "Add module" and pick Latency. It comes in as `LAT-01`, switched off and matching every path.
2. Set its path to one of your endpoints, `/api/feed` say, its delay to 800 ms and its jitter to 0, and switch it on.
3. Flip ARM in the top bar.
4. Use the app.

The request now takes 800 ms longer, and the log tags it with what happened and the rule that did it:

```
11:55:55.960  GET     200    802ms  /api/feed  << +800ms latency:LAT-01
```

An Error module starts at a 500 on 10% of the requests it matches; raise its probability to 100 and every matching request fails. The Monitor tab shows the traffic as a chart, and clicking a request opens what happened to it: the status the API sent and the one the app got, the delay Vulna added, and the rule that fired.

## Keep it in a file

The panel saved those rules to `vulna.toml` in the folder you started Vulna from. Commit that file and everyone on the team breaks things the same way. You can write it by hand too:

```toml
[[upstream]]
name = "api"
url = "http://localhost:3000"

[[rule]]
id = "slow-feed"
module = "latency"
method = "GET"
path = "/api/feed"
delay_ms = 800
jitter_ms = 200

[[rule]]
id = "orders-500"
module = "error"
path = "/api/orders/**"
probability = 30
status = 500
```

With an `[[upstream]]` in the file, `vulna` alone is enough. Add `--no-save` while you're only trying things, so the panel leaves the file alone.

## Play a scenario

A scenario turns disturbances on and off over time. Go to the Scenarios tab, pick `preset:subway-tunnel` and press Play: 30 s of a good connection, then 10 s with no network at all, then 20 s of 3G. Watch what your app does when the tunnel starts, and whether it recovers when it ends.

## Next

- [Web apps](web.md) and [mobile apps](mobile.md): where to point the app, CORS, emulators and phones.
- [Rules and modules](rules.md): everything Vulna can break and how rules combine.
- [Scenarios](scenarios.md): timelines and presets.
- [Device view](device-view.md): your app's screen next to its traffic.
- [CI](ci.md): `vulna run` around your tests, with a report.
