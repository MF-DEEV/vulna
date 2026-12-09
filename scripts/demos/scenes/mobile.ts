// The Device view's Android mirror and iOS Simulator. Each scene brings its
// device up before the take and puts everything back afterwards: an emulator
// on ports of its own with a private adb server, and an iOS Simulator that is
// created for the take and deleted after it (unless DEMO_IOS_UDID names one).
import { existsSync } from "node:fs";
import { homedir } from "node:os";
import { join } from "node:path";

import type { Subprocess } from "bun";

import type { Director } from "../lib/director.ts";
import { logRow, tab } from "../lib/panel.ts";
import type { PanelScene } from "../lib/scene.ts";
import { setRule, arm } from "../lib/stack.ts";

/** The first Android SDK that has the emulator: DEMO_ANDROID_SDK, ANDROID_HOME, and so on. */
const SDK =
  [
    process.env["DEMO_ANDROID_SDK"],
    process.env["ANDROID_HOME"],
    process.env["ANDROID_SDK_ROOT"],
    join(homedir(), "Library/Android/sdk"),
    join(homedir(), "Android/Sdk"),
  ].find((dir) => dir !== undefined && existsSync(join(dir, "emulator/emulator"))) ??
  join(homedir(), "Library/Android/sdk");
const AVD = process.env["DEMO_AVD"] ?? "vulna-e2e";
const ADB = join(SDK, "platform-tools/adb");
const ADB_PORT = "19437";
const EMU_PORTS = { console: 19454, adb: 19455 };
const SERIAL = `127.0.0.1:${String(EMU_PORTS.adb)}`;

async function sh(cmd: string[], env: Record<string, string> = {}): Promise<string> {
  const proc = Bun.spawn(cmd, { env: { ...process.env, ...env }, stdout: "pipe", stderr: "pipe" });
  const [out, err] = await Promise.all([
    new Response(proc.stdout).text(),
    new Response(proc.stderr).text(),
  ]);
  if ((await proc.exited) !== 0) throw new Error(`${cmd.join(" ")}: ${err || out}`);
  return out.trim();
}

const adb = (...args: string[]) => sh([ADB, ...args], { ANDROID_ADB_SERVER_PORT: ADB_PORT });

let emulator: Subprocess | null = null;

async function bootEmulator(): Promise<void> {
  // Another emulator on these ports would answer for this one.
  const taken = await adb("devices").catch(() => "");
  if (taken.includes(SERIAL)) throw new Error(`a device is already connected as ${SERIAL}`);
  emulator = Bun.spawn(
    [
      join(SDK, "emulator/emulator"),
      "-avd",
      AVD,
      "-no-window",
      "-no-audio",
      "-no-boot-anim",
      "-no-snapshot-save",
      "-ports",
      `${String(EMU_PORTS.console)},${String(EMU_PORTS.adb)}`,
    ],
    { stdout: "ignore", stderr: "ignore" },
  );
  console.log(`  started the emulator (pid ${String(emulator.pid)})`);
  let booted = false;
  for (let i = 0; i < 180 && !booted; i++) {
    if (emulator.exitCode !== null) throw new Error(`the emulator for the AVD ${AVD} exited`);
    await adb("connect", SERIAL).catch(() => "");
    const prop = await adb("-s", SERIAL, "shell", "getprop", "sys.boot_completed").catch(() => "");
    booted = prop === "1";
    if (!booted) await Bun.sleep(1000);
  }
  if (!booted) throw new Error(`the emulator for the AVD ${AVD} didn't boot in 3 minutes`);
  // Keep the screen awake and unlocked for the take.
  await adb("-s", SERIAL, "shell", "svc", "power", "stayon", "true");
  await adb("-s", SERIAL, "shell", "input", "keyevent", "KEYCODE_WAKEUP");
  await adb("-s", SERIAL, "shell", "wm", "dismiss-keyguard").catch(() => "");
}

async function stopEmulator(): Promise<void> {
  if (emulator === null) return;
  emulator.kill("SIGTERM");
  await Promise.race([emulator.exited, Bun.sleep(15_000)]);
  if (emulator.exitCode === null) emulator.kill("SIGKILL");
  emulator = null;
}

/** Stops the private adb server, once Vulna (which uses it too) has stopped. */
async function stopAdb(): Promise<void> {
  await adb("kill-server").catch(() => "");
}

/** Taps a point of the device's screen, as a share of its width and height. */
async function tapAt(d: Director, x: number, y: number): Promise<void> {
  const box = await d.page.locator(".dv-canvas").boundingBox();
  if (box === null) throw new Error("no device screen");
  await d.click({ x: box.x + box.width * x, y: box.y + box.height * y });
}

export const android: PanelScene = {
  kind: "panel",
  name: "device-android",
  about:
    "The Android mirror: an emulator's screen in the panel, the shop in its browser, taps going back",
  traffic: 0,
  env: { ANDROID_ADB_SERVER_PORT: ADB_PORT, ANDROID_HOME: SDK },
  setup: async () => {
    await bootEmulator();
    await setRule("slow-catalog", { enabled: true });
    await arm(true);
  },
  viewport: { width: 1440, height: 1000 },
  output: { speed: 1.5, width: 1200, fps: 10, poster: 6 },
  cleanup: stopEmulator,
  after: stopAdb,
  run: async (d, { page, action }) => {
    await tab(page, "Device");
    await action();
    await d.wait(1000);
    await d.click(page.getByRole("radio", { name: "Android", exact: true }));
    await d.wait(900);
    await d.click(page.getByRole("button", { name: "Mirror" }));
    await page.locator(".dv-canvas").waitFor({ timeout: 60_000 });
    await logRow(page, "/api/products", 60_000);
    await d.wait(2500);
    // The category chips sit under the search field on a phone.
    await tapAt(d, 0.55, 0.41);
    await logRow(page, /\+1\d{3}ms/);
    await d.wait(2500);
    // A finger scrolling the list.
    const box = await page.locator(".dv-canvas").boundingBox();
    if (box !== null) {
      const at = (y: number) => ({ x: box.x + box.width * 0.5, y: box.y + box.height * y });
      await d.drag(at(0.75), at(0.4), 700);
    }
    await d.wait(1800);
  },
};

let simulator: { udid: string; created: boolean; wasBooted: boolean } | null = null;

async function bootSimulator(): Promise<void> {
  const named = process.env["DEMO_IOS_UDID"];
  if (named !== undefined) {
    const state = await sh(["xcrun", "simctl", "list", "devices", named]);
    simulator = { udid: named, created: false, wasBooted: state.includes("(Booted)") };
  } else {
    const runtimes = JSON.parse(await sh(["xcrun", "simctl", "list", "-j", "runtimes"])) as {
      runtimes: { identifier: string; isAvailable: boolean; platform?: string }[];
    };
    const runtime = runtimes.runtimes.find((r) => r.isAvailable && r.identifier.includes("iOS"));
    if (runtime === undefined) throw new Error("no iOS runtime installed");
    const udid = await sh([
      "xcrun",
      "simctl",
      "create",
      "Vulna demo",
      "com.apple.CoreSimulator.SimDeviceType.iPhone-17",
      runtime.identifier,
    ]);
    simulator = { udid, created: true, wasBooted: false };
    console.log(`  created the iOS Simulator ${udid}`);
  }
  await sh(["xcrun", "simctl", "bootstatus", simulator.udid, "-b"]);
  // Safari's first launch on a new simulator can outlast simctl's openurl,
  // so it starts here, before the take.
  await sh(["xcrun", "simctl", "launch", simulator.udid, "com.apple.mobilesafari"]);
  await Bun.sleep(8000);
}

async function removeSimulator(): Promise<void> {
  if (simulator === null) return;
  // A simulator someone had running stays running.
  if (!simulator.wasBooted) {
    await sh(["xcrun", "simctl", "shutdown", simulator.udid]).catch(() => "");
  }
  if (simulator.created) {
    await sh(["xcrun", "simctl", "delete", simulator.udid]);
    console.log(`  deleted the iOS Simulator ${simulator.udid}`);
  }
  simulator = null;
}

export const ios: PanelScene = {
  kind: "panel",
  name: "device-ios",
  about: "The iOS Simulator view: the shop in the simulator's Safari next to its traffic",
  traffic: 0,
  setup: async () => {
    await bootSimulator();
    await setRule("catalog-500", { enabled: true });
    await arm(true);
  },
  viewport: { width: 1440, height: 1000 },
  output: { speed: 1.25, width: 1200, fps: 10, poster: 6 },
  cleanup: removeSimulator,
  run: async (d, { page, action }) => {
    await tab(page, "Device");
    await action();
    await d.wait(1000);
    await d.click(page.getByRole("radio", { name: "iOS", exact: true }));
    await d.wait(900);
    await d.click(page.getByRole("button", { name: "Mirror" }));
    await page.locator(".dv-canvas").waitFor({ timeout: 90_000 });
    await logRow(page, "500 injected", 60_000);
    await d.wait(4000);
    await d.click(await logRow(page, "500 injected"));
    await d.wait(3000);
  },
};
