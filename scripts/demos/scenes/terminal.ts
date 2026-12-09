// Terminal takes, recorded with VHS from the tapes in tapes/.
import { copyFile, writeFile } from "node:fs/promises";
import { join } from "node:path";

import type { TapeScene } from "../lib/scene.ts";
import { PORTS, arm, setRule } from "../lib/stack.ts";

const API = `http://127.0.0.1:${String(PORTS.shopApi)}`;
const PAGES = `http://127.0.0.1:${String(PORTS.shopWeb)}`;
const TERMINAL = { width: 1000, fps: 10, poster: 4, lossy: 80, motion: 90 } as const;

export const cli: TapeScene = {
  kind: "tape",
  name: "cli",
  about:
    "The terminal: vulna.toml with two upstreams, the banner, and the request log as it breaks",
  tape: "cli.tape",
  shop: true,
  traffic: 1.5,
  output: { speed: 1.2, ...TERMINAL, poster: 9 },
  prepare: async (work) => {
    await writeFile(
      join(work, "vulna.toml"),
      `[[upstream]]
name = "shop-api"
url = "${API}"

[[upstream]]
name = "shop-pages"
url = "${PAGES}"
prefix = "/shop"
strip_prefix = true

[[rule]]
id = "slow-catalog"
module = "latency"
method = "GET"
path = "/api/products"
delay_ms = 1200
jitter_ms = 300

[[rule]]
id = "images-404"
module = "error"
path = "/img/**"
status = 404
probability = 40
`,
    );
  },
};

export const run: TapeScene = {
  kind: "tape",
  name: "ci-run",
  about:
    "vulna run: a scenario around a command, its exit code, and an --expect check that fails it",
  tape: "run.tape",
  shop: true,
  output: { speed: 2, ...TERMINAL, poster: 10 },
  prepare: async (work) => {
    await copyFile(
      join(import.meta.dir, "../tapes/checkout-check.ts"),
      join(work, "checkout-check.ts"),
    );
    await writeFile(
      join(work, "vulna.toml"),
      `seed = 7

[[upstream]]
name = "shop-api"
url = "${API}"

[[scenario]]
id = "deploy"
name = "A deploy"
description = "Half the orders get a 503 for 8 s while the API restarts."

[[scenario.block]]
name = "restart"
track = "api"
start_ms = 0
duration_ms = 8000
module = "error"
method = "POST"
path = "/api/orders"
status = 503
probability = 50
`,
    );
  },
};

export const exports: TapeScene = {
  kind: "tape",
  name: "export",
  about: "HAR and the session report from the control API",
  tape: "export.tape",
  vulna: true,
  traffic: 8,
  setup: async () => {
    await setRule("slow-catalog", { enabled: true });
    await setRule("images-404", { enabled: true });
    await setRule("catalog-junk", { enabled: true });
    await arm(true);
    await Bun.sleep(8000);
  },
  output: { speed: 1.6, ...TERMINAL, poster: 7 },
};

export const api: TapeScene = {
  kind: "tape",
  name: "control-api",
  about: "The control API with curl: arm, add a seeded Mutate rule, the same mangled answer twice",
  tape: "api.tape",
  vulna: true,
  output: { speed: 2, ...TERMINAL, poster: 9 },
};

export const playwright: TapeScene = {
  kind: "tape",
  name: "ci-playwright",
  about: "The Playwright helper: the demo shop's bug-hunting tests under vulna run",
  tape: "playwright.tape",
  output: { speed: 1.4, ...TERMINAL, poster: 12 },
};
