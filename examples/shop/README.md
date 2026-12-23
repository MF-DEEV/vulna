# Halftone, a shop to break

Halftone is a small online print shop with its own JSON API. It has a catalogue with search, product pages with reviews, a cart, a checkout form and an order history, and every print has an image. It handles failure the way a careful app does: skeletons while it loads, retries for errors that tend to go away, a time limit on its requests, and a message with a Try again button when something fails for good.

It also has a few bugs that only show up when the network or the API misbehaves. Finding them with Vulna is the point of this example.

## Run it

You need [Bun](https://bun.sh) 1.3 or later and Vulna. If you don't have it [installed](../../docs/getting-started.md#install), build it from the root of this repo, panel first so the binary can serve it:

```
cd panel && bun install && bun run build && cd ..
cargo build --release
```

Start the shop. It has no dependencies, so there is nothing to install:

```
cd examples/shop
bun start
```

The shop serves its pages on `http://localhost:5173` and its API on `http://localhost:3000`. The pages send their API calls to Vulna's proxy on port 8080, so start Vulna in a second terminal, in the same folder:

```
../../target/release/vulna
```

(Or `vulna`, if you installed it.) Vulna reads the [`vulna.toml`](vulna.toml) in this folder. It forwards the proxy to the shop's API, serves the shop's pages on `http://localhost:8070` for the Device view, and loads the rules and scenarios below, all switched off. Open the panel at `http://localhost:8090` and go to the Device tab: the shop is on the left and its traffic on the right. You can also open the shop at `http://localhost:8070` or `http://localhost:5173` in a tab of its own. Both send their API calls through the proxy.

Every rule starts off, and Vulna starts SAFE. Flip ARM in the top bar, then switch a rule on in the Rack and use the shop.

Vulna saves what you change in the Rack to this folder's `vulna.toml`, so switching rules on and off shows up in `git status`. To keep the file as it is while you play, start Vulna with `--no-save`:

```
../../target/release/vulna --no-save
```

## What to try

| Rule               | What it does                                | What to watch                                                                                             |
| ------------------ | ------------------------------------------- | --------------------------------------------------------------------------------------------------------- |
| `slow-catalog`     | 1.5 s (±0.5 s) on the catalogue             | Skeletons, then the prints                                                                                |
| `catalog-500`      | 500 on the catalogue                        | An error with Try again. A 500 isn't retried                                                              |
| `catalog-busy`     | 503 on half the catalogue requests          | Up to two retries, "Still trying" in the meantime. Set it to 100% and the shop gives up after three tries |
| `catalog-cut`      | Cuts the catalogue's body halfway           | The shop retries a body that broke off                                                                    |
| `catalog-junk`     | Corrupts 15% of the values in the catalogue | Prints with a broken id are left out, and the shop says how many                                          |
| `product-hang`     | A product page that never answers           | "The shop is taking too long to answer" after 5 s                                                         |
| `slow-images`      | Images over EDGE                            | Images paint top to bottom, slowly                                                                        |
| `images-404`       | 404 on 40% of the images                    | A note where the image should be                                                                          |
| `checkout-timeout` | The order times out after 16 s              | The shop stops waiting after 15 s and says the order may have gone through                                |
| `api-down`         | The whole API goes offline                  | "Can't reach the shop" after two retries                                                                  |

The detail drawer shows each request's original and delivered status, and body capture is on in `vulna.toml`, so you can compare what the API sent with what the shop got. Pick a request in the log to see it next to the screen.

## Things to find

Five bugs are hidden in the shop. Each one has a rule (or a scenario) that brings it out. Try to find them before you open the hints. They are all marked `Fragile on purpose` in the code.

1. The reviews under a print don't always load. Try `reviews-hang`.
2. A product page can get stuck on "Loading print…" forever, although the request finished. Try `product-junk` and open a few prints. Keep the browser's console open.
3. Orders can end up in the order history twice. Try `checkout-slow`, then `checkout-502`, and look at Orders afterwards.
4. The shop has an offline banner. When does it show up? Try `api-down`, or play `train-ride`.
5. A search can show results for something you didn't type. Try `search-jitter` and type `sun` quickly, one letter at a time.

<details>
<summary>1. Reviews that load forever</summary>

The reviews come from a plain `fetch` with no time limit and no retry, unlike every other request in the shop. When the reviews service hangs, the spinner stays up for good. Give the request a time limit (`AbortSignal.timeout`) and show an error with Try again when it runs out.

</details>

<details>
<summary>2. A crash on a null price</summary>

The product page calls `product.price.toFixed(2)`. When Mutate turns the price into `null` or a string, that line throws, the page never leaves its loading state, and the only trace is a `TypeError` in the console. The drawer shows the request as a 200 with `mutated` on it. The catalogue guards against this and shows "Price unknown" instead. Check the shape of what the API sends before you render it, and give the page an error state for data it can't show.

</details>

<details>
<summary>3. Duplicate orders</summary>

There are two ways in. With `checkout-slow`, "Place order" stays enabled while the order is on its way, so a second click sends a second order. With `checkout-502`, the order reaches the API and only the answer is lost on the way back. The shop says "You haven't been charged, so try again", which isn't true, and trying again places the order a second time. Disable the button while the request runs, and send an idempotency key with the order so the server can recognise a retry. When the answer is lost, don't tell the user the order failed: say you don't know, and check.

</details>

<details>
<summary>4. An offline banner that never shows</summary>

The banner listens to `navigator.onLine`, which only knows whether the device has a network. When the API is unreachable and the Wi-Fi is fine, every request fails and the banner stays hidden. Decide that you're offline from the requests that fail instead.

</details>

<details>
<summary>5. Search answers out of order</summary>

Every keystroke sends a request, and nothing cancels the one before. With jitter, the answer for `su` can arrive after the answer for `sun` and replace it. Abort the previous request when a new one starts (or drop answers for anything but the latest query), and debounce the input.

</details>

## Scenarios

`vulna.toml` has three scenarios. Play them from the Scenarios tab, or from the command line with `vulna run`.

- `flash-sale`: the API's GETs slow down, then 40% of the catalogue requests get a 429 and checkout takes 3 s, then it calms down. A minute long.
- `train-ride`: 20 s of 3G, a 10 s tunnel with no network, then 20 s of EDGE, over and over.
- `bad-release`: 30 s of corrupted product data, with the reviews hanging for 20 s of it.

The presets work too. `preset:subway-tunnel` makes a good first one.

## On a phone

Let the proxy and the frontend listen on your network:

```
../../target/release/vulna --host 0.0.0.0 --frontend-host 0.0.0.0
```

Then open `http://<your computer's LAN address>:8070` on the phone. The shop sends its API calls to port 8080 on the same address, which is the proxy. Anyone on the network can reach both ports while this runs.

## Settings

| Variable        | Default                      |                                                                                                 |
| --------------- | ---------------------------- | ----------------------------------------------------------------------------------------------- |
| `SHOP_WEB_PORT` | `5173`                       | the shop's pages                                                                                |
| `SHOP_API_PORT` | `3000`                       | the shop's API                                                                                  |
| `SHOP_HOST`     | `127.0.0.1`                  | the address both listen on                                                                      |
| `SHOP_API_URL`  | port 8080 on the page's host | where the pages send API calls. Set it to `http://localhost:3000` to use the shop without Vulna |

A page also takes `?api=<url>` and keeps it for the tab, which is how the tests point it at a proxy on another port. The API keeps orders in memory, so they're gone when it stops. The only card it takes is the test card, `4242 4242 4242 4242`.

## Tests

The shop's end-to-end tests are in [`packages/playwright/e2e`](../../packages/playwright/e2e/shop.e2e.ts). They use the Playwright helper to start a Vulna for each worker, switch the rules above on for one test at a time, and check that each thing to find is still there to be found. Run them from `packages/`:

```
bun install
bun run test:e2e
```

The shop's own tests (its API and its request helper) run with `bun install && bun run test` in this folder.
