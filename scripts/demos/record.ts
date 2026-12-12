// Re-records the README's and the landing page's demos.
//
//   bun run record                 every scene
//   bun run record rack monitor    the scenes named, or every scene whose name starts so
//   bun run record --list          the scenes
//   bun run record --reencode hero  the files again, from the last take's frames
//   bun run record --reencode --web the same, but only the landing page's MP4s and posters
//
// Needs a release build of Vulna with the panel (VULNA_BIN, or
// ../../target/release/vulna), Playwright's Chromium, ffmpeg, gifski, and vhs
// for the terminal scenes. See docs/media/README.md.
import { mkdir, rm, symlink } from "node:fs/promises";
import { join } from "node:path";

import { type Browser, chromium } from "playwright-core";

import { Director, installCursor } from "./lib/director.ts";
import {
  MEDIA,
  Recorder,
  encodeConcat,
  reencodeSideBySide,
  reencodeTake,
  sideBySide,
} from "./lib/record.ts";
import type { PanelScene, Scene, TapeScene } from "./lib/scene.ts";
import {
  DEFAULT_PORTS,
  OUT,
  PANEL,
  ROOT,
  VULNA_BIN,
  startDemo,
  startShop,
  startVulna,
  stopAll,
  track,
  traffic,
} from "./lib/stack.ts";
import { scenes } from "./scenes/index.ts";

const argv = process.argv.slice(2);
// --reencode turns the frames of the last take into media again, for tuning sizes.
const reencode = argv.includes("--reencode");
// --web leaves the README's GIFs alone and writes only the landing page's
// MP4s and posters.
const web = argv.includes("--web");
const opts = { gif: !web };
// --child records the one scene named, in this process. Without it, each scene
// gets a process of its own, so one that hangs or crashes can't take the
// browser or the ports of the next one with it.
const child = argv.includes("--child");
const FLAGS = ["--reencode", "--web", "--child", "--list"];
const unknown = argv.filter((a) => a.startsWith("-") && !FLAGS.includes(a));
if (unknown.length > 0) {
  console.error(`unknown option ${unknown.join(", ")}; the options are ${FLAGS.join(", ")}`);
  process.exit(2);
}
const args = argv.filter((a) => !a.startsWith("--") || a === "--list");
if (args.includes("--list")) {
  for (const s of scenes) console.log(`${s.name.padEnd(22)} ${s.about}`);
  process.exit(0);
}
const picked =
  args.length === 0
    ? scenes
    : scenes.filter((s) =>
        args.some((a) => s.name === a || (!child && s.name.startsWith(`${a}-`))),
      );
if (picked.length === 0) {
  console.error(`no scene called ${args.join(", ")}; --list shows them`);
  process.exit(2);
}
if (!reencode && !(await Bun.file(VULNA_BIN).exists())) {
  console.error(
    `no Vulna at ${VULNA_BIN}; build it with the panel first (see docs/media/README.md)`,
  );
  process.exit(2);
}

/** What the scene being recorded must undo, whichever way the run ends. */
let undo: (() => Promise<void>)[] = [];

async function undoAll(): Promise<void> {
  for (const step of undo) {
    await step().catch((e: unknown) => {
      console.error("  cleanup failed:", e);
    });
  }
  undo = [];
}

process.on("SIGINT", () => {
  void undoAll().then(() => process.exit(130));
});

const SCENE_LIMIT_S = 240;

async function panelScene(scene: PanelScene): Promise<void> {
  let browser: Browser | undefined;
  let shoppers: { stop: () => Promise<void> } | null = null;
  // Undone in this order: the scene's devices, the browser, the traffic,
  // the shop and Vulna, then what has to outlive Vulna (an adb server).
  undo = [
    async () => {
      await scene.cleanup?.();
    },
    async () => {
      await browser?.close();
    },
    async () => {
      await shoppers?.stop();
    },
    stopAll,
    async () => {
      await scene.after?.();
    },
  ];
  let recs: Recorder[] = [];
  try {
    const demo = scene.stack === "demo";
    const flags = {
      ...(scene.args === undefined ? {} : { args: scene.args }),
      ...(scene.env === undefined ? {} : { env: scene.env }),
    };
    if (!demo) await startShop();
    const vulna = demo
      ? await startDemo(flags)
      : await startVulna({
          ...flags,
          ...(scene.config === undefined ? {} : { config: scene.config }),
        });
    const perSecond = scene.traffic ?? (demo ? 0 : 8);
    shoppers = perSecond > 0 ? traffic(perSecond) : null;
    const executablePath = process.env["PLAYWRIGHT_CHROMIUM_PATH"];
    browser = await chromium.launch({
      ...(executablePath === undefined ? {} : { executablePath }),
      args: ["--hide-scrollbars", "--force-device-scale-factor=2"],
      // Ctrl-C is handled below, so the scene's own cleanup runs before the browser goes.
      handleSIGINT: false,
      handleSIGTERM: false,
      handleSIGHUP: false,
    });
    await scene.setup?.();
    const context = await browser.newContext({
      viewport: scene.viewport ?? { width: 1440, height: 900 },
      deviceScaleFactor: 2,
      colorScheme: "dark",
      acceptDownloads: true,
    });
    await installCursor(context);
    if (scene.tour !== true) {
      await context.addInitScript(() => {
        localStorage.setItem("vulna.tour", JSON.stringify({ status: "finished" }));
      });
    }
    const page = await context.newPage();
    await page.goto(scene.url ?? PANEL);
    await page.waitForLoadState("networkidle").catch(() => {});
    const d = new Director(page);
    await d.place({ x: (scene.viewport?.width ?? 1440) * 0.55, y: 260 });
    const run = scene.run(d, {
      page,
      vulna,
      context,
      action: async (others = []) => {
        recs = await Promise.all(
          [page, ...others].map((p, i) =>
            Recorder.start(p, i === 0 ? scene.name : `${scene.name}-${String(i)}`),
          ),
        );
      },
    });
    let timer: ReturnType<typeof setTimeout> | undefined;
    await Promise.race([
      run,
      new Promise((_, reject) => {
        timer = setTimeout(() => {
          reject(new Error(`${scene.name} took over ${String(SCENE_LIMIT_S)} s`));
        }, SCENE_LIMIT_S * 1000);
      }),
    ]).finally(() => {
      clearTimeout(timer);
    });
    const [main] = recs;
    if (main === undefined) throw new Error(`${scene.name} never started its recording`);
    await Promise.all(recs.map((r) => r.stop()));
    if (scene.panes === undefined) {
      await main.encode(scene.output, opts);
    } else {
      const { clips, height } = scene.panes;
      const panes = recs.map((rec, i) => {
        const clip = clips[i];
        if (clip === undefined) throw new Error(`${scene.name}: no clip for page ${String(i)}`);
        return { rec, clip };
      });
      await sideBySide(scene.name, panes, height, scene.output, opts);
    }
  } finally {
    await undoAll();
  }
}

/**
 * The banner lists the Device view's tools by path. Where a system-wide one
 * exists, the tapes name it, so a take doesn't show a home folder.
 */
async function bannerTools(): Promise<Record<string, string>> {
  const tools: Record<string, string> = {};
  const chrome = "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome";
  if (process.env["VULNA_CHROMIUM"] === undefined && (await Bun.file(chrome).exists())) {
    tools["VULNA_CHROMIUM"] = chrome;
  }
  const adb = "/opt/homebrew/bin/adb";
  if (process.env["VULNA_ADB"] === undefined && (await Bun.file(adb).exists())) {
    tools["VULNA_ADB"] = adb;
  }
  return tools;
}

/**
 * A folder with `vulna` in it, linked to VULNA_BIN, for the tapes to find
 * first on PATH whatever the binary is called.
 */
async function vulnaOnPath(): Promise<string> {
  const bin = join(OUT, "bin");
  await rm(bin, { recursive: true, force: true });
  await mkdir(bin, { recursive: true });
  await symlink(VULNA_BIN, join(bin, "vulna"));
  return bin;
}

async function tapeScene(scene: TapeScene): Promise<void> {
  if (!DEFAULT_PORTS) {
    throw new Error(`${scene.name}: the tapes type out ports 19400 and up; unset DEMO_PORT_BASE`);
  }
  let shoppers: { stop: () => Promise<void> } | null = null;
  undo = [
    async () => {
      await shoppers?.stop();
    },
    stopAll,
  ];
  try {
    if (scene.shop === true || scene.vulna === true) await startShop();
    if (scene.vulna === true) await startVulna();
    shoppers = (scene.traffic ?? 0) > 0 ? traffic(scene.traffic) : null;
    const dir = join(OUT, "tapes");
    const work = join(OUT, "tape-work", scene.name);
    await rm(work, { recursive: true, force: true });
    await mkdir(work, { recursive: true });
    await mkdir(dir, { recursive: true });
    await scene.prepare?.(work);
    await scene.setup?.();
    const bin = await vulnaOnPath();
    const proc = track(
      Bun.spawn(["vhs", join(import.meta.dir, "tapes", scene.tape)], {
        // Tapes write their video into the folder they run in.
        cwd: dir,
        env: {
          ...process.env,
          VULNA_BIN,
          REPO: ROOT,
          DEMO_WORK: work,
          ...(await bannerTools()),
          PATH: `${bin}:${process.env["PATH"] ?? ""}`,
        },
        stdout: "inherit",
        stderr: "inherit",
      }),
      "vhs",
    );
    if ((await proc.exited) !== 0) throw new Error(`vhs ${scene.tape} failed`);
    await encodeConcat(
      join(dir, `${scene.name}.mp4`),
      scene.name,
      scene.output,
      1,
      true,
      undefined,
      opts,
    );
  } finally {
    await undoAll();
  }
}

async function inChild(scene: Scene): Promise<void> {
  const proc = Bun.spawn(["bun", import.meta.path, "--child", scene.name], {
    stdout: "inherit",
    stderr: "inherit",
  });
  // A scene that outlives its limit by far gets Ctrl-C, so it cleans up after
  // itself, and SIGKILL a minute later if that doesn't end it.
  const timers = [
    setTimeout(
      () => {
        proc.kill("SIGINT");
      },
      (SCENE_LIMIT_S + 120) * 1000,
    ),
    setTimeout(
      () => {
        proc.kill("SIGKILL");
      },
      (SCENE_LIMIT_S + 180) * 1000,
    ),
  ];
  const code = await proc.exited;
  for (const t of timers) clearTimeout(t);
  if (code !== 0) throw new Error(`exited with ${String(code)}`);
}

const failed: string[] = [];
for (const scene of picked) {
  if (!child && !reencode) {
    console.log(`> ${scene.name}: ${scene.about}`);
    try {
      await inChild(scene);
    } catch (e) {
      console.error(`  ${scene.name} failed:`, e);
      failed.push(scene.name);
    }
    continue;
  }
  const started = Date.now();
  try {
    if (reencode) {
      if (scene.kind === "tape") {
        const input = join(OUT, "tapes", `${scene.name}.mp4`);
        await encodeConcat(input, scene.name, scene.output, 1, true, undefined, opts);
      } else if (scene.panes !== undefined) {
        const { clips, height } = scene.panes;
        await reencodeSideBySide(scene.name, clips, height, scene.output, opts);
      } else {
        await reencodeTake(scene.name, scene.output, opts);
      }
    } else {
      await (scene.kind === "panel" ? panelScene(scene) : tapeScene(scene));
    }
    const gif = Bun.file(join(MEDIA, `${scene.name}.gif`));
    const mp4 = Bun.file(join(MEDIA, `${scene.name}.mp4`));
    const kb = (n: number) => `${String(Math.round(n / 1024))} KB`;
    console.log(
      `  ${scene.name}.gif ${kb(gif.size)}, .mp4 ${kb(mp4.size)} in ${String(Math.round((Date.now() - started) / 1000))} s`,
    );
  } catch (e) {
    console.error(`  ${scene.name} failed:`, e);
    failed.push(scene.name);
  }
}
await undoAll();
if (child) process.exit(failed.length > 0 ? 1 : 0);
if (failed.length > 0) {
  console.error(`failed: ${failed.join(", ")}`);
  process.exit(1);
}
