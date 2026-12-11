// Records a real session for the CI section's chart: starts the Halftone shop, runs
// `vulna run` with a scenario around drive.ts, and writes src/data/session.json.
//
//   VULNA_BIN=../target/release/vulna bun run record
import { join } from "node:path";

const root = join(import.meta.dir, "../..");
const vulna = process.env["VULNA_BIN"] ?? join(root, "target/release/vulna");
const scenario = process.env["RECORD_SCENARIO"] ?? "preset:subway-tunnel";
const webPort = process.env["SHOP_WEB_PORT"] ?? "19240";
const apiPort = process.env["SHOP_API_PORT"] ?? "19241";

const shop = Bun.spawn(["bun", join(root, "examples/shop/server.ts")], {
  env: { ...process.env, SHOP_WEB_PORT: webPort, SHOP_API_PORT: apiPort },
  stdout: "ignore",
  stderr: "inherit",
});
try {
  for (let i = 0; ; i++) {
    if (shop.exitCode !== null) throw new Error("the shop stopped; is its port in use?");
    if (i > 50) throw new Error("the shop didn't start");
    try {
      if ((await fetch(`http://127.0.0.1:${webPort}/config.json`)).ok) break;
    } catch {
      // Not listening yet.
    }
    await Bun.sleep(100);
  }
  const run = Bun.spawn(
    [
      vulna,
      "run",
      "-q",
      "--no-save",
      "-c",
      join(root, "examples/shop/vulna.toml"),
      "-t",
      `http://127.0.0.1:${apiPort}`,
      "-p",
      "0",
      "--panel-port",
      "0",
      "--frontend",
      `http://127.0.0.1:${webPort}`,
      "--frontend-port",
      "0",
      "-s",
      scenario,
      "--seed",
      "7",
      "--",
      "bun",
      join(import.meta.dir, "drive.ts"),
    ],
    {
      env: { ...process.env, SHOP_URL: `http://127.0.0.1:${webPort}`, RECORD_SCENARIO: scenario },
      stdout: "inherit",
      stderr: "inherit",
    },
  );
  process.exitCode = await run.exited;
} finally {
  shop.kill();
  await shop.exited;
}
