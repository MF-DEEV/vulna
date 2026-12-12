// The particle layer: one canvas over the whole window, behind the page's
// text, where every particle moves from one shape to the next. A frame is
// two shapes, where each stands on screen (a centre in CSS pixels, a scale and
// a rotation), and how far along the morph is. The morph itself runs in the
// vertex shader: each particle starts at its own moment, swings out on the
// way, and lands lit for its new shape.

import { Geometry, Mesh, Program, Renderer } from "ogl";

import { randoms, sceneDpr } from "../../../panel/src/gl/common.ts";
import { KIND, type Shape } from "./shapes.ts";

export type Mat3 = [number, number, number, number, number, number, number, number, number];

export const IDENTITY: Mat3 = [1, 0, 0, 0, 1, 0, 0, 0, 1];

/** Where a shape stands on screen. */
export interface Placement {
  x: number;
  y: number;
  /** CSS pixels per unit of the shape. */
  scale: number;
  rot: Mat3;
  alpha: number;
}

export interface Frame {
  from: Shape;
  to: Shape;
  fromAt: Placement;
  toAt: Placement;
  /** 0 is all `from`, 1 is all `to`. */
  progress: number;
  /** How far particles swing out mid-morph, in CSS pixels. */
  swirl: number;
}

const VERT = /* glsl */ `
precision highp float;
attribute vec3 aFrom;
attribute vec3 aTo;
attribute vec4 aFromColor;
attribute vec4 aToColor;
attribute vec4 aMisc;
attribute vec4 aRand;

uniform vec2 uViewport;
uniform float uDpr;
uniform float uTime;
uniform float uProgress;
uniform float uWindow;
uniform float uSwirl;
uniform vec3 uFromAt;
uniform vec3 uToAt;
uniform mat3 uFromRot;
uniform mat3 uToRot;
uniform float uFromOcc;
uniform float uToOcc;
uniform float uFromAlpha;
uniform float uToAlpha;

varying vec4 vColor;

const float FLOW_FROM = ${String(-0.58)};
const float FLOW_TO = ${String(0.58)};

// Requests flow along their lane, so these kinds move on their own.
vec4 animated(vec3 p, float kind) {
  if (abs(kind - ${KIND.flow.toFixed(1)}) < 0.5) {
    float u = fract(p.x + uTime * (0.07 + 0.05 * p.z));
    float fade = smoothstep(0.0, 0.06, u) * (1.0 - smoothstep(0.94, 1.0, u));
    return vec4(mix(FLOW_FROM, FLOW_TO, u), p.y, 0.0, fade);
  }
  if (abs(kind - ${KIND.broken.toFixed(1)}) < 0.5) {
    float u = fract(p.x + uTime * (0.06 + 0.04 * p.z));
    float x = mix(FLOW_FROM, -0.1, min(u / 0.8, 1.0));
    float fade = smoothstep(0.0, 0.08, u) * (1.0 - smoothstep(0.8, 1.0, u));
    float shake = sin(uTime * 40.0 + p.z * 20.0) * 0.012 * smoothstep(0.7, 0.85, u);
    return vec4(x, p.y + shake, 0.0, fade);
  }
  return vec4(p, 1.0);
}

// Radius and alpha for a particle of a kind, lit by how near it is.
vec2 light(float kind, vec3 p, float size, float alpha, float occ) {
  float len = max(length(p), 1e-4);
  float depth = (p.z / len + 1.0) * 0.5;
  if (abs(kind - ${KIND.sphere.toFixed(1)}) < 0.5) {
    return vec2(size * (0.33 + depth), alpha * (0.25 + 0.75 * depth));
  }
  if (abs(kind - ${KIND.ring.toFixed(1)}) < 0.5) {
    float hidden = (p.z < 0.0 && length(p.xy) < occ) ? 0.0 : 1.0;
    return vec2(size * (0.75 + 0.5 * depth), alpha * (0.45 + 0.55 * depth) * hidden);
  }
  if (abs(kind - ${KIND.solid.toFixed(1)}) < 0.5) {
    float d = clamp(0.5 + p.z * 0.9, 0.0, 1.0);
    return vec2(size * (0.75 + 0.5 * d), alpha * (0.55 + 0.45 * d));
  }
  return vec2(size, alpha);
}

void main() {
  vec4 fa = animated(aFrom, aMisc.y);
  vec3 fp = uFromRot * fa.xyz;
  vec2 fl = light(aMisc.y, fp, aMisc.x, aFromColor.a * fa.w, uFromOcc);
  vec4 ta = animated(aTo, aMisc.w);
  vec3 tp = uToRot * ta.xyz;
  vec2 tl = light(aMisc.w, tp, aMisc.z, aToColor.a * ta.w, uToOcc);

  float delay = aRand.x * (1.0 - uWindow);
  float t = smoothstep(delay, delay + uWindow, uProgress);

  vec2 a = uFromAt.xy + fp.xy * uFromAt.z;
  vec2 b = uToAt.xy + tp.xy * uToAt.z;
  vec2 px = mix(a, b, t);
  // Out and back on the way, curling a little, so the cloud breathes.
  float swing = sin(t * 3.14159265);
  vec2 dir = normalize(aRand.yz - 0.5 + 1e-4);
  px += (dir + vec2(-dir.y, dir.x) * (aRand.w - 0.5)) * swing * uSwirl * (0.35 + aRand.w);

  // Never smaller than about a pixel, so small screens still show the shapes.
  float radius = max(mix(fl.x * uFromAt.z, tl.x * uToAt.z, t), 0.7);
  float alpha = mix(fl.y * uFromAlpha, tl.y * uToAlpha, t);
  // Flat particles (a picture) hold still; the rest twinkle a little.
  float still = step(abs(aMisc.y) + abs(aMisc.w), 0.5);
  alpha *= mix(0.86 + 0.14 * sin(uTime * (0.8 + aRand.w * 1.7) + aRand.x * 40.0), 1.0, still);

  vColor = vec4(mix(aFromColor.rgb, aToColor.rgb, t), alpha);
  gl_Position = vec4(px.x / uViewport.x * 2.0 - 1.0, 1.0 - px.y / uViewport.y * 2.0, 0.0, 1.0);
  gl_PointSize = alpha < 0.004 ? 0.0 : max(1.0, radius * 2.0 * uDpr * 1.6);
}
`;

const FRAG = /* glsl */ `
precision highp float;
varying vec4 vColor;
void main() {
  float d = length(gl_PointCoord - 0.5) * 2.0;
  // A solid disc (the particle's radius) with a soft glow around it.
  float core = 1.0 - smoothstep(0.54, 0.64, d);
  float glow = (1.0 - smoothstep(0.3, 1.0, d)) * 0.22;
  float a = (core + glow) * vColor.a;
  if (a < 0.003) discard;
  gl_FragColor = vec4(vColor.rgb * a, a);
}
`;

export interface Engine {
  readonly count: number;
  draw(frame: Frame, time: number): void;
  resize(): void;
  /** Called when WebGL breaks or frames come too slowly to animate. */
  onFail: (() => void) | null;
  destroy(): void;
}

/**
 * Device pixels per CSS pixel for a full-window canvas: up to 1.5, but never
 * more than about 3.2 million pixels in all, so a big, sharp screen doesn't
 * cost four times what a laptop does. Never under 1.
 */
export function budgetDpr(width: number, height: number, ratio: number, max = 1.5): number {
  const budget = 3_200_000;
  const fit = Math.sqrt(budget / Math.max(1, width * height));
  return Math.max(1, Math.min(max, ratio, fit));
}

export function createEngine(canvas: HTMLCanvasElement, count: number): Engine {
  // The watch on frame times lowers the ceiling; the window's size sets the rest.
  let ceiling = 1.5;
  let dpr = budgetDpr(innerWidth, innerHeight, sceneDpr(ceiling));
  const renderer = new Renderer({
    canvas,
    dpr,
    alpha: true,
    premultipliedAlpha: true,
    antialias: false,
    powerPreference: "high-performance",
  });
  const gl = renderer.gl;
  gl.clearColor(0, 0, 0, 0);

  const attr = (size: number) => ({
    size,
    data: new Float32Array(count * size),
    usage: gl.DYNAMIC_DRAW,
  });
  const geometry = new Geometry(gl, {
    aFrom: attr(3),
    aTo: attr(3),
    aFromColor: attr(4),
    aToColor: attr(4),
    aMisc: attr(4),
    aRand: { size: 4, data: randoms(count, 41) },
  });
  const u = {
    uViewport: { value: [1, 1] },
    uDpr: { value: dpr },
    uTime: { value: 0 },
    uProgress: { value: 0 },
    uWindow: { value: 0.55 },
    uSwirl: { value: 0 },
    uFromAt: { value: [0, 0, 1] },
    uToAt: { value: [0, 0, 1] },
    uFromRot: { value: [...IDENTITY] },
    uToRot: { value: [...IDENTITY] },
    uFromOcc: { value: 0 },
    uToOcc: { value: 0 },
    uFromAlpha: { value: 1 },
    uToAlpha: { value: 1 },
  };
  const program = new Program(gl, {
    vertex: VERT,
    fragment: FRAG,
    uniforms: u,
    transparent: true,
    depthTest: false,
    depthWrite: false,
  });
  program.setBlendFunc(gl.ONE, gl.ONE_MINUS_SRC_ALPHA);
  const mesh = new Mesh(gl, { geometry, program, mode: gl.POINTS, frustumCulled: false });

  let loadedFrom: Shape | null = null;
  let loadedTo: Shape | null = null;
  const data = (name: string) => {
    const a = geometry.attributes[name];
    if (!a?.data) throw new Error(`no attribute ${name}`);
    return a;
  };
  const load = (side: "from" | "to", shape: Shape) => {
    const pos = data(side === "from" ? "aFrom" : "aTo");
    const col = data(side === "from" ? "aFromColor" : "aToColor");
    (pos.data as Float32Array).set(shape.pos);
    (col.data as Float32Array).set(shape.color);
    pos.needsUpdate = true;
    col.needsUpdate = true;
    const misc = data("aMisc");
    const m = misc.data as Float32Array;
    const offset = side === "from" ? 0 : 2;
    for (let i = 0; i < count; i++) {
      m[i * 4 + offset] = shape.misc[i * 2] ?? 0;
      m[i * 4 + offset + 1] = shape.misc[i * 2 + 1] ?? 0;
    }
    misc.needsUpdate = true;
  };

  const resize = () => {
    dpr = budgetDpr(innerWidth, innerHeight, sceneDpr(ceiling));
    renderer.dpr = dpr;
    renderer.setSize(innerWidth, innerHeight);
    u.uViewport.value = [innerWidth, innerHeight];
    u.uDpr.value = dpr;
  };
  resize();

  // A watch on how fast frames come: fewer pixels first, then give up.
  let frames = 0;
  let windowStart = 0;
  let slow = 0;
  let failed = false;
  const engine: Engine = {
    count,
    onFail: null,
    draw(frame, time) {
      if (failed) return;
      if (frame.from !== loadedFrom) {
        load("from", frame.from);
        loadedFrom = frame.from;
      }
      if (frame.to !== loadedTo) {
        load("to", frame.to);
        loadedTo = frame.to;
      }
      u.uTime.value = time;
      u.uProgress.value = frame.progress;
      u.uSwirl.value = frame.swirl;
      u.uFromAt.value = [frame.fromAt.x, frame.fromAt.y, frame.fromAt.scale];
      u.uToAt.value = [frame.toAt.x, frame.toAt.y, frame.toAt.scale];
      u.uFromRot.value = frame.fromAt.rot;
      u.uToRot.value = frame.toAt.rot;
      u.uFromOcc.value = frame.from.occluder;
      u.uToOcc.value = frame.to.occluder;
      u.uFromAlpha.value = frame.fromAt.alpha;
      u.uToAlpha.value = frame.toAt.alpha;
      renderer.render({ scene: mesh });

      const now = performance.now();
      frames++;
      if (windowStart === 0) windowStart = now;
      if (now - windowStart >= 1000) {
        const fps = (frames * 1000) / (now - windowStart);
        canvas.dataset["fps"] = fps.toFixed(0);
        frames = 0;
        windowStart = now;
        if (document.hidden) return;
        if (fps < 24) {
          slow++;
          if (dpr > 1) {
            ceiling = Math.max(1, dpr - 0.25);
            resize();
          } else if (slow >= 5) {
            fail();
          }
        } else {
          slow = 0;
        }
      }
    },
    resize,
    destroy() {
      failed = true;
      canvas.removeEventListener("webglcontextlost", onLost);
      gl.getExtension("WEBGL_lose_context")?.loseContext();
    },
  };
  /** Frames are not counted while the tab sleeps. */
  document.addEventListener("visibilitychange", () => {
    windowStart = 0;
    frames = 0;
  });
  const fail = () => {
    if (failed) return;
    engine.destroy();
    engine.onFail?.();
  };
  const onLost = (ev: Event) => {
    ev.preventDefault();
    fail();
  };
  canvas.addEventListener("webglcontextlost", onLost);
  return engine;
}

/** A rotation of `angle` radians around a unit `axis`. */
export function rotation(axis: readonly [number, number, number], angle: number): Mat3 {
  const [x, y, z] = axis;
  const c = Math.cos(angle);
  const s = Math.sin(angle);
  const t = 1 - c;
  // Column-major, as GLSL reads a mat3.
  return [
    t * x * x + c,
    t * x * y + s * z,
    t * x * z - s * y,
    t * x * y - s * z,
    t * y * y + c,
    t * y * z + s * x,
    t * x * z + s * y,
    t * y * z - s * x,
    t * z * z + c,
  ];
}

/**
 * How fast a dragged shape turns for a pointer move of `dx`, `dy` CSS pixels:
 * the side facing the viewer follows the pointer. Screen y grows downwards,
 * so a turn about x by a positive angle lifts the front, and dragging down
 * needs a negative one.
 */
export function dragTurn(dx: number, dy: number): { yaw: number; pitch: number } {
  return { yaw: dx * 0.008, pitch: -dy * 0.006 };
}

/** `a` then `b`: the rotation that applies `a` first. */
export function multiply(b: Mat3, a: Mat3): Mat3 {
  const out = new Array<number>(9).fill(0) as Mat3;
  for (let col = 0; col < 3; col++) {
    for (let row = 0; row < 3; row++) {
      let sum = 0;
      for (let k = 0; k < 3; k++) sum += (b[k * 3 + row] ?? 0) * (a[col * 3 + k] ?? 0);
      out[col * 3 + row] = sum;
    }
  }
  return out;
}
