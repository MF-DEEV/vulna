# Test helpers

`packages/` holds three TypeScript packages for driving Vulna from tests:

- `@vulna/client`, a typed client for the [control API](control-api.md). Its types come from the bindings the Rust types generate, so they can't drift from the API.
- `@vulna/playwright`, a Playwright fixture.
- `@vulna/detox`, lifecycle hooks for Detox, or any Jest suite.

They aren't published to npm yet. They are TypeScript sources that Playwright, Bun and Node 22.18 or later run as they are, and for now they are used inside this repo's bun workspace.

## Client

```ts
import { VulnaClient } from "@vulna/client";

const vulna = new VulnaClient(); // VULNA_PANEL_URL, or http://127.0.0.1:8090
await vulna.enableRule("orders-500");
await vulna.play("preset:subway-tunnel", { atMs: 30_000 });
await vulna.waitForBlock("tunnel");
const report = await vulna.report();
```

The client has a method for each call in the control API except the Device view's, the Mutate preview and the raw WebSocket feed: ARM and capture, rules (`patchRule` changes some keys and keeps the rest; a patch that changes `module` keeps only the match keys), scenarios with import and export, the player, events and captured bodies, the report and HAR. Request and response types come from the bindings too.

- `waitForBlock` waits until a block of the playing scenario is on, by its name or index, and `waitForStop` until the scenario stops. Both follow the WebSocket feed from the moment they are called, so a short block that comes later isn't missed. Call them before the block can start.
- An error answer throws a `VulnaError` with the HTTP status (0 when Vulna couldn't be reached) and, when the API names one, the `field` and `block` at fault.

`VulnaScope` wraps a client and remembers what it changes: rules, the scenarios it added, the player, ARM and capture. `restore()` puts all of it back. A scenario that was playing before (the one `vulna run` plays, say) carries on where it would be by then, without stopping on the way, and one that SAFE paused plays on when ARM comes back.

`startVulna({ target, config, scenario })` starts `vulna run` on free ports (`VULNA_BIN`, or `vulna` on `PATH`), waits for its ready file, and returns the addresses, a client and `stop()`. It runs until `stop()`, unless `args` has a `--duration` of its own.

## Playwright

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

The example above comes from the [demo shop's tests](../packages/playwright/e2e/shop.e2e.ts), which show both ways (`bun run test:e2e` in `packages/`).

## Detox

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

`setupVulna` registers Jest's `beforeAll`, `afterEach` and `afterAll` hooks. It attaches to Vulna (or starts one) before the file's tests, puts back what each test changed after it, and stops what it started at the end.

- On Android, it makes the proxy's port the device's own `localhost` port (`device.reverseTcpPort`), so the app reaches the proxy at `http://localhost:<port>` as it would on the machine. An iOS Simulator shares the Mac's network and needs nothing.
- `launchArgs()` passes that address to the app as `vulnaProxyUrl`. The app reads it (with `react-native-launch-arguments`, say) and uses it as its API base.
- Jest runs these TypeScript sources through a transform, as React Native projects' `babel-jest` with `@babel/preset-typescript` does, as long as `transformIgnorePatterns` lets `@vulna` through.

The helper's tests run against a real Vulna, with a stand-in for Detox's `device`. It hasn't been tried with Jest, Detox or a React Native app yet.
