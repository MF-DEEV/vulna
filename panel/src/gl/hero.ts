import {
  Camera,
  Geometry,
  Mat4,
  Mesh,
  Program,
  Renderer,
  Transform,
  type OGLRenderingContext,
} from "ogl";
import type { RequestEvent } from "../bindings/RequestEvent";
import { tokenNumber, tokenRgb } from "../lib/tokens";
import { fibonacciSphere, mulberry32, randoms, sceneDpr } from "./common";
import { pulseKind, pulseSeconds, type PulseKind } from "./pulses";

/**
 * The Monitor's hero: a sphere of points with a fan of filaments that meet in
 * a core, after the reference's agent sphere. Every request Vulna logs becomes
 * a pulse that flows along a filament into the core, and what a module did to
 * it changes how it gets there (see pulses.ts). Hover a pulse to see its
 * request, click it to open it, drag to turn the sphere.
 */

export interface HeroState {
  armed: boolean;
  online: boolean;
  selectedSeq: number | null;
}

export interface HeroCallbacks {
  /** The pulse under the pointer changed; `null` when there is none. */
  onHover: (event: RequestEvent | null, x: number, y: number) => void;
  onPick: (event: RequestEvent) => void;
  /** WebGL broke or is too slow to animate; the caller shows the still picture. */
  onFail: () => void;
}

export interface HeroScene {
  push(events: readonly RequestEvent[]): void;
  setState(state: HeroState): void;
  /** Animate (`true`) or hold still (`false`: off screen, reduced motion). */
  setRunning(running: boolean): void;
  /** With reduced motion, the scene redraws only when data changes. */
  setReduced(reduced: boolean): void;
  destroy(): void;
}

const SHELL_POINTS = 2600;
const FILAMENTS = 760;
const DUST = 240;
const MAX_PULSES = 320;
const TRAIL = 6;
const MAX_SPARKS = 480;
/** At most this many pulses start from one batch of events. */
const BATCH_LIMIT = 48;
const CORE: [number, number, number] = [-0.74, 0, 0];

const SHELL_VERT = /* glsl */ `
attribute vec3 position;
attribute vec4 aRand;
uniform mat4 modelViewMatrix;
uniform mat4 projectionMatrix;
uniform float uTime;
uniform float uDissolve;
uniform float uGlitch;
uniform float uScale;
uniform float uAlpha;
varying float vA;
void main() {
  float breathe = sin(uTime * 0.8 + aRand.y * 6.2831) * 0.012;
  float r = 1.0 + breathe + uDissolve * (0.15 + aRand.z * 1.1);
  vec3 p = position * r + (aRand.xyz - 0.5) * uDissolve * 0.7;
  float slot = floor(uTime * 14.0);
  float g = step(0.88, fract(sin(aRand.w * 91.7 + slot * 12.9898) * 43758.5453)) * uGlitch;
  p.x += g * (aRand.x - 0.5) * 0.4;
  vec4 mv = modelViewMatrix * vec4(p, 1.0);
  gl_Position = projectionMatrix * mv;
  float depth = clamp((-mv.z - 3.7) / 2.0, 0.0, 1.0);
  float side = smoothstep(-0.95, 0.85, position.x);
  gl_PointSize = uScale * (0.8 + aRand.w * 1.6) * (1.3 - depth * 0.55);
  vA = uAlpha * (0.14 + 0.86 * (1.0 - depth)) * (0.3 + 0.7 * side) * (1.0 - uDissolve * 0.5);
}`;

const DOT_FRAG = /* glsl */ `
precision mediump float;
uniform vec3 uColor;
varying float vA;
void main() {
  float d = length(gl_PointCoord - 0.5);
  float a = smoothstep(0.5, 0.06, d) * vA;
  gl_FragColor = vec4(uColor * a, a);
}`;

const FILAMENT_VERT = /* glsl */ `
attribute vec3 position;
attribute float aT;
attribute vec4 aRand;
uniform mat4 modelViewMatrix;
uniform mat4 projectionMatrix;
uniform vec3 uCore;
uniform float uDissolve;
uniform float uAlpha;
varying float vA;
void main() {
  float r = 1.0 + uDissolve * (0.15 + aRand.z * 1.1);
  vec3 shell = position * r + (aRand.xyz - 0.5) * uDissolve * 0.7;
  vec3 p = mix(uCore, shell, aT);
  gl_Position = projectionMatrix * modelViewMatrix * vec4(p, 1.0);
  vA = uAlpha * mix(0.2, 0.035, aT) * (0.5 + aRand.w * 0.5) * (1.0 - uDissolve * 0.85);
}`;

const LINE_FRAG = /* glsl */ `
precision mediump float;
uniform vec3 uColor;
varying float vA;
void main() {
  gl_FragColor = vec4(uColor * vA, vA);
}`;

const DUST_VERT = /* glsl */ `
attribute vec4 aRand;
uniform mat4 modelViewMatrix;
uniform mat4 projectionMatrix;
uniform vec3 uCore;
uniform float uTime;
uniform float uScale;
uniform float uAlpha;
varying float vA;
void main() {
  float t = fract(uTime * (0.025 + aRand.x * 0.05) + aRand.y);
  vec3 dir = normalize(vec3(-1.0, (aRand.z - 0.5) * 1.5, (aRand.w - 0.5) * 1.5));
  vec3 p = uCore + dir * t * (0.5 + aRand.x * 0.9);
  gl_Position = projectionMatrix * modelViewMatrix * vec4(p, 1.0);
  gl_PointSize = uScale * (1.0 + aRand.w * 1.4);
  vA = uAlpha * (1.0 - t) * smoothstep(0.0, 0.08, t) * 0.75;
}`;

const CORE_VERT = /* glsl */ `
attribute vec3 position;
uniform mat4 modelViewMatrix;
uniform mat4 projectionMatrix;
uniform float uScale;
uniform float uFlash;
uniform float uAlpha;
varying float vA;
void main() {
  gl_Position = projectionMatrix * modelViewMatrix * vec4(position, 1.0);
  gl_PointSize = uScale * (34.0 + uFlash * 30.0);
  vA = uAlpha * (0.55 + uFlash * 0.6);
}`;

const CORE_FRAG = /* glsl */ `
precision mediump float;
uniform vec3 uColor;
varying float vA;
void main() {
  float d = length(gl_PointCoord - 0.5) * 2.0;
  float a = (exp(-d * 5.5) * 0.9 + exp(-d * 18.0)) * vA;
  gl_FragColor = vec4(uColor * a, a);
}`;

/** Points whose positions, colours and sizes the CPU writes every frame. */
const DYNAMIC_VERT = /* glsl */ `
attribute vec3 position;
attribute vec3 aColor;
attribute vec2 aSizeAlpha;
uniform mat4 modelViewMatrix;
uniform mat4 projectionMatrix;
uniform float uScale;
varying vec3 vColor;
varying float vA;
void main() {
  gl_Position = projectionMatrix * modelViewMatrix * vec4(position, 1.0);
  gl_PointSize = uScale * aSizeAlpha.x;
  vColor = aColor;
  vA = aSizeAlpha.y;
}`;

const DYNAMIC_FRAG = /* glsl */ `
precision mediump float;
varying vec3 vColor;
varying float vA;
void main() {
  float d = length(gl_PointCoord - 0.5) * 2.0;
  float a = (smoothstep(1.0, 0.0, d) * 0.55 + exp(-d * 6.0) * 0.8) * vA;
  gl_FragColor = vec4(vColor * a, a);
}`;

interface Pulse {
  event: RequestEvent;
  kind: PulseKind;
  /** Filament index: where on the shell it starts. */
  lane: number;
  t0: number;
  dur: number;
  seed: number;
  /** Where it was when a drop snapped it off, and how it flies from there. */
  snap?: { at: [number, number, number]; v: [number, number, number]; t: number };
  landed: boolean;
}

interface Spark {
  p: [number, number, number];
  v: [number, number, number];
  t0: number;
  life: number;
  color: [number, number, number];
  size: number;
}

type Vec3T = [number, number, number];

function dynamicPoints(gl: OGLRenderingContext, count: number, scale: { value: number }) {
  const position = new Float32Array(count * 3);
  const color = new Float32Array(count * 3);
  const sizeAlpha = new Float32Array(count * 2);
  const geometry = new Geometry(gl, {
    position: { size: 3, data: position, usage: gl.DYNAMIC_DRAW },
    aColor: { size: 3, data: color, usage: gl.DYNAMIC_DRAW },
    aSizeAlpha: { size: 2, data: sizeAlpha, usage: gl.DYNAMIC_DRAW },
  });
  const program = new Program(gl, {
    vertex: DYNAMIC_VERT,
    fragment: DYNAMIC_FRAG,
    uniforms: { uScale: scale },
    transparent: true,
    depthTest: false,
    depthWrite: false,
  });
  program.setBlendFunc(gl.ONE, gl.ONE);
  const mesh = new Mesh(gl, { geometry, program, mode: gl.POINTS, frustumCulled: false });
  let n = 0;
  return {
    mesh,
    begin() {
      n = 0;
    },
    add(p: Vec3T, c: Vec3T, size: number, alpha: number) {
      if (n >= count) return;
      position.set(p, n * 3);
      color.set(c, n * 3);
      sizeAlpha[n * 2] = size;
      sizeAlpha[n * 2 + 1] = alpha;
      n++;
    },
    end() {
      const attrs = geometry.attributes;
      for (const key of ["position", "aColor", "aSizeAlpha"]) {
        const attr = attrs[key];
        if (attr) attr.needsUpdate = true;
      }
      geometry.setDrawRange(0, n);
      mesh.visible = n > 0;
    },
  };
}

const easeIn = (t: number) => t * t * (1.6 - 0.6 * t);
const clamp01 = (t: number) => Math.min(1, Math.max(0, t));

export function createHeroScene(canvas: HTMLCanvasElement, cb: HeroCallbacks): HeroScene {
  const dprMax = tokenNumber("--gl-dpr-max", 1.75);
  let dpr = sceneDpr(dprMax);
  const renderer = new Renderer({
    canvas,
    dpr,
    alpha: true,
    premultipliedAlpha: true,
    antialias: false,
    powerPreference: "low-power",
  });
  const gl = renderer.gl;
  gl.clearColor(0, 0, 0, 0);

  const colors = {
    pass: tokenRgb("--gl-pass", "#8ff0f5"),
    shell: tokenRgb("--gl-shell", "#5fd3df"),
    safe: tokenRgb("--gl-safe", "#9aa0ad"),
    latency: tokenRgb("--gl-latency", "#4fb6d6"),
    broken: tokenRgb("--gl-broken", "#ff6d58"),
    mutate: tokenRgb("--gl-mutate", "#e6f86a"),
    core: tokenRgb("--gl-core", "#d8fbff"),
  };
  const shellColor = { value: [...colors.shell] as Vec3T };
  const coreColor = { value: [...colors.core] as Vec3T };
  const scale = { value: dpr };
  const time = { value: 0 };
  const dissolve = { value: 0 };
  const glitch = { value: 0 };
  const alpha = { value: 1 };
  const flash = { value: 0 };
  const core = { value: CORE };

  const camera = new Camera(gl, { fov: 30, near: 0.1, far: 40 });
  camera.position.set(0, 0, 4.7);
  const scene = new Transform();
  const root = new Transform();
  root.position.set(0.3, 0, 0);
  root.setParent(scene);
  const spinner = new Transform();
  spinner.setParent(root);

  const dirs = fibonacciSphere(SHELL_POINTS);
  const shell = new Mesh(gl, {
    geometry: new Geometry(gl, {
      position: { size: 3, data: dirs },
      aRand: { size: 4, data: randoms(SHELL_POINTS, 11) },
    }),
    program: additive(gl, SHELL_VERT, DOT_FRAG, {
      uTime: time,
      uDissolve: dissolve,
      uGlitch: glitch,
      uScale: scale,
      uAlpha: alpha,
      uColor: shellColor,
    }),
    mode: gl.POINTS,
    frustumCulled: false,
  });
  shell.setParent(spinner);

  // The fan: filaments from the core to shell points on the far side.
  const rand = mulberry32(5);
  const lanes: Vec3T[] = [];
  for (let i = 0; i < SHELL_POINTS && lanes.length < FILAMENTS; i++) {
    const x = dirs[i * 3] ?? 0;
    if (x > -0.3 && rand() < 0.5) lanes.push([x, dirs[i * 3 + 1] ?? 0, dirs[i * 3 + 2] ?? 0]);
  }
  const linePos = new Float32Array(lanes.length * 6);
  const lineT = new Float32Array(lanes.length * 2);
  const lineRand = new Float32Array(lanes.length * 8);
  lanes.forEach((d, i) => {
    linePos.set(d, i * 6);
    linePos.set(d, i * 6 + 3);
    lineT[i * 2] = 0;
    lineT[i * 2 + 1] = 1;
    const r = [rand(), rand(), rand(), rand()];
    lineRand.set(r, i * 8);
    lineRand.set(r, i * 8 + 4);
  });
  const filaments = new Mesh(gl, {
    geometry: new Geometry(gl, {
      position: { size: 3, data: linePos },
      aT: { size: 1, data: lineT },
      aRand: { size: 4, data: lineRand },
    }),
    program: additive(gl, FILAMENT_VERT, LINE_FRAG, {
      uCore: core,
      uDissolve: dissolve,
      uAlpha: alpha,
      uColor: shellColor,
    }),
    mode: gl.LINES,
    frustumCulled: false,
  });
  filaments.setParent(spinner);

  const dust = new Mesh(gl, {
    geometry: new Geometry(gl, {
      position: { size: 3, data: new Float32Array(DUST * 3) },
      aRand: { size: 4, data: randoms(DUST, 23) },
    }),
    program: additive(gl, DUST_VERT, DOT_FRAG, {
      uCore: core,
      uTime: time,
      uScale: scale,
      uAlpha: alpha,
      uColor: shellColor,
    }),
    mode: gl.POINTS,
    frustumCulled: false,
  });
  dust.setParent(spinner);

  const coreMesh = new Mesh(gl, {
    geometry: new Geometry(gl, { position: { size: 3, data: new Float32Array(CORE) } }),
    program: additive(gl, CORE_VERT, CORE_FRAG, {
      uScale: scale,
      uFlash: flash,
      uAlpha: alpha,
      uColor: coreColor,
    }),
    mode: gl.POINTS,
    frustumCulled: false,
  });
  coreMesh.setParent(spinner);

  const pulsesLayer = dynamicPoints(gl, MAX_PULSES * TRAIL, scale);
  pulsesLayer.mesh.setParent(spinner);
  const sparksLayer = dynamicPoints(gl, MAX_SPARKS, scale);
  sparksLayer.mesh.setParent(spinner);

  const pulses: Pulse[] = [];
  const sparks: Spark[] = [];
  let state: HeroState = { armed: false, online: true, selectedSeq: null };
  let running = false;
  let reduced = false;
  let destroyed = false;
  let frame = 0;
  let last = 0;
  let clock = 0;
  let lastOffline = -Infinity;
  let spin = 0;
  // Dragging turns the sphere; it eases back when let go.
  const drag = { active: false, moved: 0, x: 0, y: 0, yaw: 0, pitch: 0, vyaw: 0, vpitch: 0 };
  const pointer = { inside: false, x: 0, y: 0 };
  let hovered: RequestEvent | null = null;
  const mvp = new Mat4();
  const heads: { x: number; y: number; event: RequestEvent }[] = [];

  // OGL writes the canvas's CSS size, so the size comes from its container.
  const box = canvas.parentElement ?? canvas;
  const resize = () => {
    const w = box.clientWidth;
    const h = box.clientHeight;
    if (w === 0 || h === 0) return;
    renderer.dpr = dpr;
    renderer.setSize(w, h);
    scale.value = dpr;
    camera.perspective({ aspect: w / h });
    // Narrow canvases pull the camera back so the sphere still fits.
    camera.position.z = w / h < 1.1 ? 4.7 * (1.1 / (w / h)) ** 0.8 : 4.7;
    if (!running) render(performance.now());
  };
  const resizeObserver = new ResizeObserver(resize);
  resizeObserver.observe(box);

  const shellPoint = (lane: number): Vec3T => lanes[lane] ?? [1, 0, 0];

  const pulseColor = (p: Pulse): Vec3T => {
    if (state.selectedSeq !== null && p.event.seq === state.selectedSeq) return colors.mutate;
    switch (p.kind) {
      case "latency":
        return colors.latency;
      case "mutate":
        return colors.mutate;
      case "error":
      case "drop":
      case "offline":
        return colors.broken;
      case "timeout":
        return colors.pass;
      default:
        return state.armed ? colors.pass : colors.safe;
    }
  };

  /** Where pulse `p` is at progress `t` (0 at the shell, 1 in the core). */
  const along = (p: Pulse, t: number, age: number): Vec3T => {
    const s = shellPoint(p.lane);
    let k = clamp01(t);
    if (p.kind === "bandwidth") {
      // Throttled: it moves in steps.
      const steps = 7;
      const step = Math.floor(k * steps);
      const within = k * steps - step;
      k = (step + Math.min(1, within / 0.3)) / steps;
    }
    const e = easeIn(k);
    const out: Vec3T = [
      s[0] + (CORE[0] - s[0]) * e,
      s[1] + (CORE[1] - s[1]) * e,
      s[2] + (CORE[2] - s[2]) * e,
    ];
    if (p.kind === "latency") {
      const wobble = Math.sin(k * Math.PI * 3 + p.seed * 6) * 0.07 * (1 - k);
      out[1] += wobble;
      out[2] += Math.cos(k * Math.PI * 2 + p.seed * 4) * 0.05 * (1 - k);
    }
    if (p.kind === "mutate") {
      const slot = Math.floor(age * 12);
      const r = mulberry32(p.event.seq * 31 + slot);
      out[0] += (r() - 0.5) * 0.07;
      out[1] += (r() - 0.5) * 0.07;
    }
    return out;
  };

  const spray = (at: Vec3T, n: number, speed: number, color: Vec3T, life: number) => {
    const r = Math.random;
    for (let i = 0; i < n; i++) {
      if (sparks.length >= MAX_SPARKS) sparks.shift();
      const theta = r() * Math.PI * 2;
      const phi = Math.acos(2 * r() - 1);
      const s = speed * (0.4 + r() * 0.8);
      sparks.push({
        p: [...at],
        v: [
          Math.sin(phi) * Math.cos(theta) * s,
          Math.sin(phi) * Math.sin(theta) * s,
          Math.cos(phi) * s,
        ],
        t0: clock,
        life: life * (0.6 + r() * 0.6),
        color,
        size: 2.2 + r() * 2.4,
      });
    }
  };

  const step = (dt: number) => {
    // Offline dissolves the cloud for a while; glitches and flashes fade.
    const target = clock - lastOffline < 2.5 ? 1 : 0;
    dissolve.value +=
      (target - dissolve.value) * Math.min(1, dt * (target > dissolve.value ? 3 : 0.8));
    glitch.value *= Math.exp(-dt * 5);
    flash.value *= Math.exp(-dt * 4);
    const spinSpeed = !state.online ? 0 : state.armed ? 0.16 : 0.06;
    spin += dt * spinSpeed;
    spinner.rotation.x = spin;
    if (!drag.active) {
      drag.yaw += drag.vyaw * dt;
      drag.pitch += drag.vpitch * dt;
      drag.vyaw *= Math.exp(-dt * 3);
      drag.vpitch *= Math.exp(-dt * 3);
      drag.yaw *= Math.exp(-dt * 0.9);
      drag.pitch *= Math.exp(-dt * 0.9);
    }
    root.rotation.y = drag.yaw;
    root.rotation.x = drag.pitch;
    // Pulses
    for (let i = pulses.length - 1; i >= 0; i--) {
      const p = pulses[i];
      if (!p) continue;
      const age = clock - p.t0;
      const t = age / p.dur;
      if (age < 0) continue;
      if (p.kind === "offline" && !p.landed) {
        p.landed = true;
        lastOffline = clock;
        spray(shellPoint(p.lane), 10, 0.5, colors.broken, 1.1);
      }
      if (p.kind === "drop" && !p.snap && t >= 0.5) {
        const at = along(p, 0.5, age);
        const s = shellPoint(p.lane);
        // Fly off sideways from the filament and outward.
        const side: Vec3T = [-(s[1] - CORE[1]), s[0] - CORE[0], 0.3 * (p.seed - 0.5)];
        const len = Math.hypot(...side) || 1;
        p.snap = {
          at,
          v: [
            (side[0] / len) * 0.9 + at[0] * 0.2,
            (side[1] / len) * 0.9 + at[1] * 0.2,
            side[2] + at[2] * 0.3,
          ],
          t: clock,
        };
        spray(at, 6, 0.35, colors.broken, 0.7);
      }
      if (
        (p.kind === "error" ||
          p.kind === "pass" ||
          p.kind === "latency" ||
          p.kind === "bandwidth" ||
          p.kind === "mutate") &&
        t >= 1 &&
        !p.landed
      ) {
        p.landed = true;
        if (p.kind === "error") {
          spray(CORE, 18, 0.9, colors.broken, 0.8);
          flash.value = Math.min(1.4, flash.value + 0.6);
        } else {
          flash.value = Math.min(1.2, flash.value + 0.06);
          if (p.kind === "mutate") glitch.value = Math.min(1, glitch.value + 0.6);
        }
      }
      const done =
        p.kind === "drop"
          ? p.snap !== undefined && clock - p.snap.t > 1.1
          : p.kind === "timeout"
            ? age > p.dur
            : p.kind === "offline"
              ? age > 0.2
              : t >= 1;
      if (done) {
        if (p.kind === "timeout") spray(along(p, 0.68, age), 8, 0.25, colors.broken, 0.7);
        pulses.splice(i, 1);
      }
    }
    // Sparks
    for (let i = sparks.length - 1; i >= 0; i--) {
      const s = sparks[i];
      if (!s) continue;
      const age = clock - s.t0;
      if (age > s.life) {
        sparks.splice(i, 1);
        continue;
      }
      const drag = Math.exp(-dt * 1.8);
      s.v = [s.v[0] * drag, s.v[1] * drag, s.v[2] * drag];
      s.p = [s.p[0] + s.v[0] * dt, s.p[1] + s.v[1] * dt, s.p[2] + s.v[2] * dt];
    }
  };

  const writeDynamic = (frozen: boolean) => {
    heads.length = 0;
    pulsesLayer.begin();
    for (const p of pulses) {
      const age = frozen ? p.dur * 0.5 : clock - p.t0;
      if (age < 0) continue;
      const t = age / p.dur;
      const color = pulseColor(p);
      const picked = state.selectedSeq !== null && p.event.seq === state.selectedSeq;
      const size = (picked ? 9 : 5.2) * (p.kind === "error" || p.kind === "drop" ? 1.15 : 1);
      let head: Vec3T;
      let a = 1;
      if (p.snap && !frozen) {
        const fly = clock - p.snap.t;
        head = [
          p.snap.at[0] + p.snap.v[0] * fly,
          p.snap.at[1] + p.snap.v[1] * fly - fly * fly * 0.4,
          p.snap.at[2] + p.snap.v[2] * fly,
        ];
        a = 1 - fly / 1.1;
        for (let k = 1; k < TRAIL; k++) {
          const f = Math.max(0, fly - k * 0.03);
          pulsesLayer.add(
            [
              p.snap.at[0] + p.snap.v[0] * f,
              p.snap.at[1] + p.snap.v[1] * f - f * f * 0.4,
              p.snap.at[2] + p.snap.v[2] * f,
            ],
            color,
            size * (1 - k / TRAIL),
            a * (1 - k / TRAIL) * 0.6,
          );
        }
      } else if (p.kind === "timeout") {
        // Travels most of the way, then holds there, flickering.
        const reach = Math.min(age / 1.1, 1) * 0.68;
        head = along(p, reach, age);
        if (age > 1.1) {
          a = 0.5 + 0.5 * Math.sin(age * 22);
          if (age > 2.1) a *= 1 - (age - 2.1) / Math.max(0.1, p.dur - 2.1);
        }
        for (let k = 1; k < TRAIL; k++) {
          pulsesLayer.add(
            along(p, Math.max(0, reach - k * 0.03), age),
            color,
            size * (1 - k / TRAIL),
            a * (1 - k / TRAIL) * 0.5,
          );
        }
      } else if (p.kind === "offline") {
        head = shellPoint(p.lane);
        a = 1 - age / 0.2;
      } else {
        head = along(p, t, age);
        for (let k = 1; k < TRAIL; k++) {
          const tk = t - k * (p.kind === "latency" ? 0.05 : 0.035);
          if (tk < 0) break;
          pulsesLayer.add(along(p, tk, age), color, size * (1 - k / TRAIL), (1 - k / TRAIL) * 0.55);
        }
      }
      const headColor: Vec3T = p.kind === "timeout" && age > 2.1 ? colors.broken : color;
      pulsesLayer.add(head, headColor, size, Math.max(0, a));
      heads.push({ ...project(head), event: p.event });
    }
    pulsesLayer.end();
    sparksLayer.begin();
    if (!frozen) {
      for (const s of sparks) {
        const k = 1 - (clock - s.t0) / s.life;
        sparksLayer.add(s.p, s.color, s.size * (0.4 + 0.6 * k), k);
      }
    }
    sparksLayer.end();
  };

  /** A point in the spinner's space, in CSS pixels on the canvas. */
  const project = (p: Vec3T): { x: number; y: number } => {
    const m = (i: number) => mvp[i] ?? 0;
    const x = m(0) * p[0] + m(4) * p[1] + m(8) * p[2] + m(12);
    const y = m(1) * p[0] + m(5) * p[1] + m(9) * p[2] + m(13);
    const w = m(3) * p[0] + m(7) * p[1] + m(11) * p[2] + m(15) || 1;
    return {
      x: ((x / w) * 0.5 + 0.5) * canvas.clientWidth,
      y: (1 - ((y / w) * 0.5 + 0.5)) * canvas.clientHeight,
    };
  };

  const updateHover = () => {
    if (!pointer.inside || drag.active) {
      if (hovered) {
        hovered = null;
        cb.onHover(null, 0, 0);
      }
      return;
    }
    let best: (typeof heads)[number] | null = null;
    let bestD = 16;
    for (const h of heads) {
      const d = Math.hypot(h.x - pointer.x, h.y - pointer.y);
      if (d < bestD) {
        best = h;
        bestD = d;
      }
    }
    const next = best?.event ?? null;
    if (next !== hovered || next) {
      hovered = next;
      cb.onHover(next, best?.x ?? 0, best?.y ?? 0);
    }
  };

  const render = (now: number) => {
    if (destroyed || canvas.clientWidth === 0) return;
    const dt = last === 0 ? 1 / 60 : Math.min(0.1, (now - last) / 1000);
    last = now;
    if (!reduced) {
      clock += dt;
      time.value = clock;
      step(dt);
    }
    const dim = state.online ? 1 : 0.4;
    alpha.value = dim;
    const tint = state.online && state.armed ? colors.shell : colors.safe;
    shellColor.value = [...tint];
    coreColor.value = state.online ? [...colors.core] : [...colors.safe];
    scene.updateMatrixWorld();
    camera.updateMatrixWorld();
    mvp.multiply(camera.projectionViewMatrix, spinner.worldMatrix);
    writeDynamic(reduced);
    renderer.render({ scene, camera });
  };

  // The frame loop, capped, with a watch on how fast frames really come.
  const fpsCap = tokenNumber("--gl-fps", 60);
  const fpsFloor = tokenNumber("--gl-fps-floor", 22);
  let frames = 0;
  let windowStart = 0;
  let slowWindows = 0;
  let hoverTick = 0;
  const loop = (now: number) => {
    if (!running || destroyed) return;
    frame = requestAnimationFrame(loop);
    if (now - last < 1000 / fpsCap - 2) return;
    render(now);
    frames++;
    if (now - hoverTick > 90) {
      hoverTick = now;
      updateHover();
    }
    if (windowStart === 0) windowStart = now;
    if (now - windowStart >= 1000) {
      const fps = (frames * 1000) / (now - windowStart);
      canvas.dataset["fps"] = fps.toFixed(0);
      frames = 0;
      windowStart = now;
      if (fps < fpsFloor) {
        slowWindows++;
        if (dpr > 1) {
          // Fewer pixels first.
          dpr = Math.max(1, dpr - 0.5);
          resize();
        } else if (slowWindows >= 4) {
          fail();
        }
      } else {
        slowWindows = 0;
      }
    }
  };

  const fail = () => {
    if (destroyed) return;
    destroy();
    cb.onFail();
  };

  const onLost = (ev: Event) => {
    ev.preventDefault();
    fail();
  };
  canvas.addEventListener("webglcontextlost", onLost);

  const local = (ev: PointerEvent) => {
    const rect = canvas.getBoundingClientRect();
    return { x: ev.clientX - rect.left, y: ev.clientY - rect.top };
  };
  const onDown = (ev: PointerEvent) => {
    if (ev.button !== 0) return;
    const at = local(ev);
    drag.active = true;
    drag.moved = 0;
    drag.x = at.x;
    drag.y = at.y;
    canvas.setPointerCapture(ev.pointerId);
  };
  const onMove = (ev: PointerEvent) => {
    const at = local(ev);
    pointer.inside = true;
    pointer.x = at.x;
    pointer.y = at.y;
    if (drag.active) {
      const dx = at.x - drag.x;
      const dy = at.y - drag.y;
      drag.moved += Math.abs(dx) + Math.abs(dy);
      drag.x = at.x;
      drag.y = at.y;
      drag.yaw += dx * 0.008;
      drag.pitch = Math.max(-0.9, Math.min(0.9, drag.pitch + dy * 0.008));
      drag.vyaw = dx * 0.5;
      drag.vpitch = dy * 0.5;
      if (!running) render(performance.now());
    } else if (!running) {
      updateHover();
    }
  };
  const onUp = (ev: PointerEvent) => {
    if (!drag.active) return;
    drag.active = false;
    if (canvas.hasPointerCapture(ev.pointerId)) canvas.releasePointerCapture(ev.pointerId);
    if (drag.moved < 5) {
      updateHover();
      if (hovered) cb.onPick(hovered);
    }
  };
  const onLeave = () => {
    pointer.inside = false;
    updateHover();
  };
  canvas.addEventListener("pointerdown", onDown);
  canvas.addEventListener("pointermove", onMove);
  canvas.addEventListener("pointerup", onUp);
  canvas.addEventListener("pointercancel", onUp);
  canvas.addEventListener("pointerleave", onLeave);

  let staticTimer: ReturnType<typeof setTimeout> | undefined;
  const redrawSoon = () => {
    if (running || staticTimer !== undefined) return;
    staticTimer = setTimeout(() => {
      staticTimer = undefined;
      render(performance.now());
    }, 250);
  };

  function destroy() {
    if (destroyed) return;
    destroyed = true;
    running = false;
    delete canvas.dataset["fps"];
    cancelAnimationFrame(frame);
    clearTimeout(staticTimer);
    resizeObserver.disconnect();
    canvas.removeEventListener("webglcontextlost", onLost);
    canvas.removeEventListener("pointerdown", onDown);
    canvas.removeEventListener("pointermove", onMove);
    canvas.removeEventListener("pointerup", onUp);
    canvas.removeEventListener("pointercancel", onUp);
    canvas.removeEventListener("pointerleave", onLeave);
    gl.getExtension("WEBGL_lose_context")?.loseContext();
  }

  resize();

  return {
    push(events) {
      // Off screen there is nothing to show; pulses from then would all play at
      // once on the way back. The feed hands over live traffic only.
      if (!running && !reduced) return;
      const take = events.slice(-BATCH_LIMIT);
      // Spread a batch over the flush interval so pulses don't start in lockstep.
      take.forEach((event, i) => {
        if (pulses.length >= MAX_PULSES) pulses.shift();
        const kind = pulseKind(event);
        pulses.push({
          event,
          kind,
          lane: Math.floor(Math.random() * lanes.length),
          t0: clock + (reduced ? 0 : (i / Math.max(1, take.length)) * 0.1),
          dur: reduced ? 1 : pulseSeconds(event, kind),
          seed: Math.random(),
          landed: false,
        });
      });
      if (reduced) {
        // Hold only the latest few as still points.
        pulses.splice(0, Math.max(0, pulses.length - 40));
        redrawSoon();
      }
    },
    setState(next) {
      state = next;
      if (!running) redrawSoon();
    },
    setRunning(next) {
      if (destroyed || next === running) return;
      running = next;
      cancelAnimationFrame(frame);
      // Only a running scene reports a frame rate.
      if (!running) delete canvas.dataset["fps"];
      if (running) {
        last = 0;
        windowStart = 0;
        frames = 0;
        frame = requestAnimationFrame(loop);
      }
    },
    setReduced(next) {
      reduced = next;
      if (reduced) {
        sparks.length = 0;
        dissolve.value = 0;
        glitch.value = 0;
      }
      if (!running) redrawSoon();
    },
    destroy,
  };
}

function additive(
  gl: OGLRenderingContext,
  vertex: string,
  fragment: string,
  uniforms: Record<string, { value: unknown }>,
): Program {
  const program = new Program(gl, {
    vertex,
    fragment,
    uniforms,
    transparent: true,
    depthTest: false,
    depthWrite: false,
  });
  program.setBlendFunc(gl.ONE, gl.ONE);
  return program;
}
