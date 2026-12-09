import { describe, expect, test } from "bun:test";
import { parseClip } from "./video";

/** A clip as vulna-device's `encode_clip` writes it. */
function clip(packets: { atMs: number; key: boolean; data: number[] }[]): ArrayBuffer {
  const codec = "avc1.640028";
  const config = [0, 0, 0, 1, 0x67, 0x64];
  const size =
    4 +
    1 +
    1 +
    codec.length +
    12 +
    config.length +
    4 +
    packets.reduce((n, p) => n + 13 + p.data.length, 0);
  const out = new Uint8Array(size);
  const view = new DataView(out.buffer);
  out.set(new TextEncoder().encode("VCLP"));
  out[4] = 1;
  out[5] = codec.length;
  out.set(new TextEncoder().encode(codec), 6);
  let at = 6 + codec.length;
  view.setUint32(at, 720, true);
  view.setUint32(at + 4, 1280, true);
  view.setUint32(at + 8, config.length, true);
  at += 12;
  out.set(config, at);
  at += config.length;
  view.setUint32(at, packets.length, true);
  at += 4;
  for (const p of packets) {
    view.setBigUint64(at, BigInt(p.atMs), true);
    out[at + 8] = p.key ? 1 : 0;
    view.setUint32(at + 9, p.data.length, true);
    out.set(p.data, at + 13);
    at += 13 + p.data.length;
  }
  return out.buffer;
}

describe("clips", () => {
  test("reads the configuration and the packets", () => {
    const parsed = parseClip(
      clip([
        { atMs: 10, key: true, data: [1, 2, 3] },
        { atMs: 20, key: false, data: [4] },
      ]),
    );
    expect(parsed?.config).toMatchObject({ codec: "avc1.640028", width: 720, height: 1280 });
    expect(parsed?.config.data.length).toBe(6);
    expect(parsed?.packets.map((p) => [p.atMs, p.key, [...p.data]])).toEqual([
      [10, true, [1, 2, 3]],
      [20, false, [4]],
    ]);
  });

  test("refuses what isn't a whole clip", () => {
    const whole = clip([{ atMs: 10, key: true, data: [1, 2, 3] }]);
    expect(parseClip(whole.slice(0, whole.byteLength - 1))).toBeNull();
    expect(parseClip(new ArrayBuffer(3))).toBeNull();
    const wrong = new Uint8Array(whole.slice(0));
    wrong[0] = 0;
    expect(parseClip(wrong.buffer)).toBeNull();
  });
});
