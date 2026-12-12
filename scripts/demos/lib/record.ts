// Records a page with the DevTools screencast (every frame Chromium paints,
// with its time), then turns the frames into a GIF for the README, MP4s for
// the landing page (one at the output width and one twice as wide, for big
// and high-density screens) and poster frames at both sizes.
import { mkdir, readFile, rename, rm, writeFile } from "node:fs/promises";
import { join } from "node:path";

import type { Page } from "playwright-core";

import { OUT, track } from "./stack.ts";

export const MEDIA = join(import.meta.dir, "../../../docs/media");

export interface Clip {
  /** CSS pixels of the page. */
  x: number;
  y: number;
  width: number;
  height: number;
}

export interface Output {
  /** Width of the GIF and the MP4, in pixels. */
  width: number;
  /** Frames a second of the GIF. The MP4 gets twice as many, up to 24. */
  fps?: number;
  /** The part of the page to keep, in CSS pixels. The whole viewport without it. */
  clip?: Clip;
  /** Seconds into the take for the poster frame. */
  poster?: number;
  /**
   * Plays the take faster than it was recorded, so a long one fits in a short
   * loop. 1 by default.
   */
  speed?: number;
  /** gifski's quality, 1 to 100. */
  quality?: number;
  /** gifski's motion and lossy quality, 1 to 100: lower is smaller and noisier. */
  motion?: number;
  lossy?: number;
}

interface Frame {
  file: string;
  t: number;
}

export class Recorder {
  private frames: Frame[] = [];
  private stopAt = 0;
  private startAt = 0;
  private dir: string;
  private scale = 1;
  private viewport = { width: 1440, height: 900 };

  readonly name: string;

  private constructor(name: string) {
    this.name = name;
    this.dir = join(OUT, "frames", name);
  }

  static async start(page: Page, name: string): Promise<Recorder> {
    const rec = new Recorder(name);
    await rm(rec.dir, { recursive: true, force: true });
    await mkdir(rec.dir, { recursive: true });
    rec.scale = await page.evaluate(() => window.devicePixelRatio);
    const cdp = await page.context().newCDPSession(page);
    const writes: Promise<void>[] = [];
    const viewport = page.viewportSize() ?? { width: 1440, height: 900 };
    rec.viewport = viewport;
    cdp.on("Page.screencastFrame", (ev) => {
      void cdp.send("Page.screencastFrameAck", { sessionId: ev.sessionId }).catch(() => {});
      // A frame painted while the page was being resized has another size.
      const { deviceWidth, deviceHeight } = ev.metadata;
      if (
        Math.round(deviceWidth) !== viewport.width ||
        Math.round(deviceHeight) !== viewport.height
      ) {
        return;
      }
      const t = ev.metadata.timestamp ?? Date.now() / 1000;
      const file = join(rec.dir, `${String(rec.frames.length).padStart(6, "0")}.jpg`);
      rec.frames.push({ file, t });
      writes.push(writeFile(file, Buffer.from(ev.data, "base64")));
    });
    await cdp.send("Page.startScreencast", {
      format: "jpeg",
      quality: 95,
      maxWidth: Math.round(viewport.width * rec.scale),
      maxHeight: Math.round(viewport.height * rec.scale),
    });
    rec.startAt = Date.now() / 1000;
    rec.finish = async () => {
      await cdp.send("Page.stopScreencast");
      rec.stopAt = Date.now() / 1000;
      await Promise.all(writes);
      await cdp.detach();
    };
    // Chromium sends a frame only when something changes, so a still page
    // needs a nudge to send its first one.
    await page.evaluate(() => {
      document.documentElement.style.outline = "0 solid transparent";
      requestAnimationFrame(() => {
        document.documentElement.style.outline = "";
      });
    });
    return rec;
  }

  private finish: () => Promise<void> = () => Promise.resolve();

  async stop(): Promise<void> {
    await this.finish();
  }

  /** Writes the frames' concat list for ffmpeg and returns its path. */
  async list(): Promise<string> {
    const frames = this.frames.filter((f) => f.t >= this.startAt - 0.05);
    if (frames.length === 0) throw new Error(`${this.name}: no frames`);
    const list: string[] = [];
    for (let i = 0; i < frames.length; i++) {
      const f = frames[i] as Frame;
      const next = frames[i + 1]?.t ?? this.stopAt;
      const from = i === 0 ? this.startAt : f.t;
      list.push(`file '${f.file}'`, `duration ${Math.max(0.001, next - from).toFixed(4)}`);
    }
    list.push(`file '${(frames.at(-1) as Frame).file}'`);
    const concat = join(this.dir, "list.txt");
    await writeFile(concat, `${list.join("\n")}\n`);
    // What --reencode needs to make the same files again from these frames.
    await writeFile(
      join(this.dir, "take.json"),
      JSON.stringify({ scale: this.scale, frame: this.frameSize }),
    );
    return concat;
  }

  get pixelRatio(): number {
    return this.scale;
  }

  /** The size every frame should have, in pixels. */
  get frameSize(): { width: number; height: number } {
    return {
      width: Math.round(this.viewport.width * this.scale),
      height: Math.round(this.viewport.height * this.scale),
    };
  }

  /** Writes the take's files into docs/media (see encodeConcat). */
  async encode(out: Output, opts: EncodeOptions = {}): Promise<void> {
    await encodeConcat(await this.list(), this.name, out, this.scale, false, this.frameSize, opts);
  }
}

export interface Pane {
  rec: Recorder;
  clip: Clip;
}

/** A take's frames as ffmpeg reads them, with the size they were captured at. */
interface Take {
  list: string;
  scale: number;
  frame: { width: number; height: number };
  clip: Clip;
}

/** What encodeConcat writes besides the MP4s and posters. */
export interface EncodeOptions {
  /** The README's GIF. Off leaves the GIF that is there alone. */
  gif?: boolean;
}

/**
 * Puts two takes recorded at the same time next to each other, at the same
 * height, and encodes them as one: `<name>.mp4` and the rest.
 */
export async function sideBySide(
  name: string,
  panes: Pane[],
  height: number,
  out: Output,
  opts: EncodeOptions = {},
) {
  const takes: Take[] = [];
  for (const pane of panes) {
    takes.push({
      list: await pane.rec.list(),
      scale: pane.rec.pixelRatio,
      frame: pane.rec.frameSize,
      clip: pane.clip,
    });
  }
  await joinTakes(name, takes, height, out, opts);
}

async function joinTakes(
  name: string,
  takes: Take[],
  height: number,
  out: Output,
  opts: EncodeOptions,
): Promise<void> {
  const dir = join(OUT, "frames", name);
  await mkdir(dir, { recursive: true });
  const inputs: string[] = [];
  const chains: string[] = [];
  // Joined at the takes' own pixel density, so the 2x MP4 has the pixels it needs.
  const tall = Math.round(height * Math.min(...takes.map((t) => t.scale)));
  for (const [i, take] of takes.entries()) {
    inputs.push("-f", "concat", "-safe", "0", "-i", take.list);
    const c = take.clip;
    const px = (n: number) => String(Math.round(n * take.scale));
    const { width, height: frameHeight } = take.frame;
    // A frame Chromium sent mid-resize can have another size; bring it in line.
    chains.push(
      `[${String(i)}:v]fps=24,scale=${String(width)}:${String(frameHeight)},crop=${px(c.width)}:${px(c.height)}:${px(c.x)}:${px(c.y)},scale=-2:${String(tall)}:flags=lanczos[v${String(i)}]`,
    );
  }
  const joined = join(dir, "joined.mp4");
  const labels = takes.map((_, i) => `[v${String(i)}]`).join("");
  await run([
    "ffmpeg",
    "-y",
    "-loglevel",
    "error",
    ...inputs,
    "-filter_complex",
    `${chains.join(";")};${labels}hstack=inputs=${String(takes.length)}:shortest=1,format=yuv420p[out]`,
    "-map",
    "[out]",
    "-c:v",
    "libx264",
    "-crf",
    "12",
    "-preset",
    "fast",
    joined,
  ]);
  const whole: Output = { ...out };
  delete whole.clip;
  await encodeConcat(joined, name, whole, 1, true, undefined, opts);
}

async function takeOf(name: string, clip: Clip): Promise<Take> {
  const dir = join(OUT, "frames", name);
  const take = JSON.parse(await readFile(join(dir, "take.json"), "utf8")) as {
    scale: number;
    frame: { width: number; height: number };
  };
  return { list: join(dir, "list.txt"), scale: take.scale, frame: take.frame, clip };
}

/** Encodes the frames of a scene's last take again, as its recording did. */
export async function reencodeTake(
  name: string,
  out: Output,
  opts: EncodeOptions = {},
): Promise<void> {
  const dir = join(OUT, "frames", name);
  const take = JSON.parse(await readFile(join(dir, "take.json"), "utf8")) as {
    scale: number;
    frame: { width: number; height: number };
  };
  await encodeConcat(join(dir, "list.txt"), name, out, take.scale, false, take.frame, opts);
}

/** Joins and encodes the last take of a side-by-side scene again, from its frames. */
export async function reencodeSideBySide(
  name: string,
  clips: Clip[],
  height: number,
  out: Output,
  opts: EncodeOptions = {},
): Promise<void> {
  const takes: Take[] = [];
  for (const [i, clip] of clips.entries()) {
    takes.push(await takeOf(i === 0 ? name : `${name}-${String(i)}`, clip));
  }
  await joinTakes(name, takes, height, out, opts);
}

async function run(cmd: string[]): Promise<void> {
  const proc = Bun.spawn(cmd, { stdout: "ignore", stderr: "pipe" });
  track(proc);
  const err = await new Response(proc.stderr).text();
  if ((await proc.exited) !== 0) throw new Error(`${cmd[0] ?? ""} failed:\n${err.slice(-2000)}`);
}

/** Scales every frame to the take's size, then keeps the clip, in pixels of the take. */
function cropFilter(out: Output, scale: number, frame?: { width: number; height: number }): string {
  const parts: string[] = [];
  if (frame !== undefined) parts.push(`scale=${String(frame.width)}:${String(frame.height)}`);
  if (out.clip !== undefined) {
    const c = out.clip;
    const px = (n: number) => String(Math.round(n * scale));
    parts.push(`crop=${px(c.width)}:${px(c.height)}:${px(c.x)}:${px(c.y)}`);
  }
  return parts.length === 0 ? "null" : parts.join(",");
}

/** How wide the source is once cropped, in pixels. */
async function sourceWidth(
  input: string,
  out: Output,
  scale: number,
  inputIsVideo: boolean,
  frame?: { width: number; height: number },
): Promise<number> {
  if (out.clip !== undefined) return Math.round(out.clip.width * scale);
  if (frame !== undefined) return frame.width;
  if (!inputIsVideo) return out.width;
  const proc = Bun.spawn(
    [
      "ffprobe",
      "-v",
      "error",
      "-select_streams",
      "v:0",
      "-show_entries",
      "stream=width",
      "-of",
      "csv=p=0",
      input,
    ],
    { stdout: "pipe", stderr: "ignore" },
  );
  const text = await new Response(proc.stdout).text();
  await proc.exited;
  return Number(text.trim()) || out.width;
}

/** Even, so H.264 takes it. */
const even = (n: number) => Math.floor(n / 2) * 2;

/**
 * Encodes a concat list (or any video ffmpeg reads) into the outputs:
 * `<name>.mp4` at the output width, `<name>@2x.mp4` twice as wide when the
 * source has the pixels for it, `<name>.jpg` and `<name>@2x.jpg` posters, and
 * the README's `<name>.gif` unless `opts.gif` is false.
 */
export async function encodeConcat(
  input: string,
  name: string,
  out: Output,
  scale = 1,
  inputIsVideo = false,
  frame?: { width: number; height: number },
  opts: EncodeOptions = {},
): Promise<void> {
  await mkdir(MEDIA, { recursive: true });
  const fps = out.fps ?? 12;
  const vfps = Math.min(24, fps * 2);
  const speed = out.speed ?? 1;
  const work = join(OUT, "encode", name);
  await rm(work, { recursive: true, force: true });
  await mkdir(work, { recursive: true });
  const src = inputIsVideo ? ["-i", input] : ["-f", "concat", "-safe", "0", "-i", input];
  const crop = cropFilter(out, scale, frame);
  const pace = speed === 1 ? "" : `,setpts=PTS/${String(speed)}`;
  const wide = even(
    Math.min(out.width * 2, await sourceWidth(input, out, scale, inputIsVideo, frame)),
  );
  // A 2x file only when it has a third more pixels than the 1x one to show.
  const sizes: [string, number, number][] = [[name, out.width, 22]];
  if (wide >= out.width * 1.3) sizes.push([`${name}@2x`, wide, 24]);

  for (const [file, width, crf] of sizes) {
    await run([
      "ffmpeg",
      "-y",
      "-loglevel",
      "error",
      ...src,
      "-vf",
      `fps=${String(vfps)},${crop},scale=${String(width)}:-2:flags=lanczos${pace},format=yuv420p`,
      "-c:v",
      "libx264",
      "-preset",
      "slow",
      "-crf",
      String(crf),
      "-tune",
      "animation",
      "-movflags",
      "+faststart",
      "-an",
      join(work, `${file}.mp4`),
    ]);
  }

  // The poster comes straight from the source, not from a compressed file,
  // `out.poster` seconds into the take as it was recorded.
  const at = Math.max(0, Math.round((out.poster ?? 1) * vfps));
  for (const [file, width] of sizes) {
    await run([
      "ffmpeg",
      "-y",
      "-loglevel",
      "error",
      ...src,
      "-vf",
      `fps=${String(vfps)},select='eq(n,${String(at)})',${crop},scale=${String(width)}:-2:flags=lanczos`,
      "-frames:v",
      "1",
      "-q:v",
      "3",
      join(work, `${file}.jpg`),
    ]);
  }

  const gif = opts.gif !== false;
  if (gif) {
    await run([
      "ffmpeg",
      "-y",
      "-loglevel",
      "error",
      ...src,
      "-vf",
      `fps=${String(fps)},${crop},scale=${String(out.width)}:-2:flags=lanczos${pace}`,
      join(work, "f%05d.png"),
    ]);
    const glob = new Bun.Glob("f*.png");
    const pngs = (await Array.fromAsync(glob.scan({ cwd: work, absolute: true }))).sort();
    await run([
      "gifski",
      "--quiet",
      "--fps",
      String(fps),
      "--quality",
      String(out.quality ?? 80),
      "--motion-quality",
      String(out.motion ?? 70),
      "--lossy-quality",
      String(out.lossy ?? 50),
      "--width",
      String(out.width),
      "-o",
      join(work, `${name}.gif`),
      ...pngs,
    ]);
  }
  // Everything lands together, so a failed encode leaves the last take whole.
  const files = sizes.flatMap(([file]) => [`${file}.mp4`, `${file}.jpg`]);
  if (gif) files.push(`${name}.gif`);
  for (const file of files) await rename(join(work, file), join(MEDIA, file));
  // A take too small for a 2x file leaves none behind from an earlier one.
  if (sizes.length === 1) {
    await rm(join(MEDIA, `${name}@2x.mp4`), { force: true });
    await rm(join(MEDIA, `${name}@2x.jpg`), { force: true });
  }
  await rm(work, { recursive: true, force: true });
}
