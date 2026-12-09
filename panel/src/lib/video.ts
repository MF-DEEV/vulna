/**
 * A phone's screen (Android, or an iOS Simulator) arrives as H.264, which the browser decodes with
 * WebCodecs: live from the device stream, and as clips (a key frame and the
 * frames up to a moment) from the recording.
 */

export const CLIP_TYPE = "application/x-vulna-clip";

export interface VideoConfig {
  codec: string;
  width: number;
  height: number;
  /** SPS and PPS, Annex B. */
  data: Uint8Array;
}

export interface VideoPacket {
  atMs: number;
  key: boolean;
  data: Uint8Array;
}

export interface Clip {
  config: VideoConfig;
  packets: VideoPacket[];
}

/** Whether this browser can decode a phone's screen. */
export const canDecodeVideo = (): boolean => typeof VideoDecoder === "function";

/** Reads a clip; see `encode_clip` in vulna-device for the layout. */
export function parseClip(buf: ArrayBuffer): Clip | null {
  const view = new DataView(buf);
  const bytes = new Uint8Array(buf);
  const magic = String.fromCharCode(...bytes.subarray(0, 4));
  if (buf.byteLength < 6 || magic !== "VCLP" || bytes[4] !== 1) return null;
  let at = 5;
  const need = (n: number) => at + n <= buf.byteLength;
  const codecLength = bytes[at] ?? 0;
  at += 1;
  if (!need(codecLength + 12)) return null;
  const codec = String.fromCharCode(...bytes.subarray(at, at + codecLength));
  at += codecLength;
  const width = view.getUint32(at, true);
  const height = view.getUint32(at + 4, true);
  const configLength = view.getUint32(at + 8, true);
  at += 12;
  if (!need(configLength + 4)) return null;
  const data = bytes.slice(at, at + configLength);
  at += configLength;
  const count = view.getUint32(at, true);
  at += 4;
  const packets: VideoPacket[] = [];
  for (let i = 0; i < count; i++) {
    if (!need(13)) return null;
    const atMs = Number(view.getBigUint64(at, true));
    const key = bytes[at + 8] === 1;
    const length = view.getUint32(at + 9, true);
    at += 13;
    if (!need(length)) return null;
    packets.push({ atMs, key, data: bytes.slice(at, at + length) });
    at += length;
  }
  return { config: { codec, width, height, data }, packets };
}

/** A key frame carries the configuration in front, so decoding can start on it. */
function chunk(config: VideoConfig, packet: VideoPacket, index: number): EncodedVideoChunk {
  const data = packet.key ? concat(config.data, packet.data) : packet.data;
  return new EncodedVideoChunk({
    type: packet.key ? "key" : "delta",
    // Only the order matters; the decoder wants them rising.
    timestamp: index * 1000,
    data,
  });
}

function concat(a: Uint8Array, b: Uint8Array): Uint8Array {
  const out = new Uint8Array(a.length + b.length);
  out.set(a);
  out.set(b, a.length);
  return out;
}

const decoderConfig = (config: VideoConfig): VideoDecoderConfig => ({
  codec: config.codec,
  codedWidth: config.width,
  codedHeight: config.height,
  optimizeForLatency: true,
});

/** The last frame of a clip, as a bitmap. */
export async function decodeClip(clip: Clip): Promise<ImageBitmap> {
  const frames: VideoFrame[] = [];
  let failure: unknown = null;
  const decoder = new VideoDecoder({
    output: (frame) => {
      // Only the last one is wanted; let the others go at once.
      frames.splice(0).forEach((f) => {
        f.close();
      });
      frames.push(frame);
    },
    error: (err) => {
      failure = err;
    },
  });
  try {
    decoder.configure(decoderConfig(clip.config));
    clip.packets.forEach((packet, i) => {
      decoder.decode(chunk(clip.config, packet, i));
    });
    await decoder.flush();
    const last = frames.pop();
    if (!last) throw failure instanceof Error ? failure : new Error("the clip held no frame");
    try {
      return await createImageBitmap(last);
    } finally {
      last.close();
    }
  } finally {
    frames.forEach((f) => {
      f.close();
    });
    if (decoder.state !== "closed") decoder.close();
  }
}

/** Two clips decode at a time; a gallery of them shouldn't swamp the decoder. */
let running = 0;
const waiting: (() => void)[] = [];
async function inTurn<T>(work: () => Promise<T>, signal?: AbortSignal): Promise<T> {
  if (running >= 2) await new Promise<void>((resolve) => waiting.push(resolve));
  // Whoever asked may have gone while it waited: pass the turn on.
  if (signal?.aborted) {
    waiting.shift()?.();
    throw new DOMException("no longer wanted", "AbortError");
  }
  running++;
  try {
    return await work();
  } finally {
    running--;
    waiting.shift()?.();
  }
}

/** A frame from the recording or a screenshot: a JPEG, or a clip to decode. */
export async function loadFrame(res: Response, signal?: AbortSignal): Promise<ImageBitmap> {
  const type = res.headers.get("content-type") ?? "";
  const buf = await res.arrayBuffer();
  if (type.startsWith(CLIP_TYPE)) {
    const clip = parseClip(buf);
    if (!clip) throw new Error("not a clip");
    if (!canDecodeVideo()) throw new Error("this browser can't decode the recording");
    return inTurn(() => decodeClip(clip), signal);
  }
  return createImageBitmap(new Blob([buf], { type }));
}

/**
 * Decodes the live stream: a configuration, then packets. Frames go to
 * `onFrame`, which must close them.
 */
export class LiveDecoder {
  private decoder: VideoDecoder | null = null;
  private config: VideoConfig | null = null;
  private index = 0;
  private waitingForKey = true;

  constructor(
    private readonly onFrame: (frame: VideoFrame) => void,
    private readonly onError: (message: string) => void,
  ) {}

  configure(config: VideoConfig): void {
    this.close();
    this.config = config;
    this.waitingForKey = true;
  }

  private open(config: VideoConfig): VideoDecoder {
    const decoder = new VideoDecoder({
      output: this.onFrame,
      error: (err) => {
        this.onError(err.message);
        // Start over at the next key frame.
        this.decoder = null;
        this.waitingForKey = true;
      },
    });
    decoder.configure(decoderConfig(config));
    this.decoder = decoder;
    return decoder;
  }

  decode(packet: VideoPacket): void {
    const config = this.config;
    if (!config || (this.waitingForKey && !packet.key)) return;
    const decoder =
      this.decoder && this.decoder.state === "configured" ? this.decoder : this.open(config);
    this.waitingForKey = false;
    // A decoder that falls behind skips ahead to the next key frame.
    if (decoder.decodeQueueSize > 30) {
      this.waitingForKey = true;
      return;
    }
    decoder.decode(chunk(config, packet, this.index++));
  }

  close(): void {
    if (this.decoder && this.decoder.state !== "closed") this.decoder.close();
    this.decoder = null;
  }
}
