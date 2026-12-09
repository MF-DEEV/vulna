import { Camera, Geometry, Mesh, Program, Renderer, Transform } from "ogl";
import type { ModuleKind } from "../bindings/ModuleKind";
import { tokenNumber, tokenRgb } from "../lib/tokens";
import { fibonacciSphere, randoms, sceneDpr } from "./common";

/**
 * Small particle spheres for module cards. Each moves the way its module
 * breaks traffic, and flares when its rule fires:
 *
 * - latency: points lag behind the spin in slow waves; a fire sends a wave down.
 * - error: a patch of the shell bursts outward in red-orange.
 * - drop: a cap of points breaks off and falls away.
 * - timeout: a ring sweeps down and dims what it passed; a fire turns it red.
 * - bandwidth: the sphere turns in jerky steps, in bands.
 * - offline: the cloud thins out and drifts apart.
 * - mutate: rows of points glitch sideways in lime.
 *
 * One WebGL context draws them all, each copied onto the card's own 2D canvas,
 * so a page of modules doesn't run into the browser's limit on contexts.
 */

export interface MiniParams {
  kind: ModuleKind;
  /** The rule is on (or a playing scenario turned it on). */
  on: boolean;
  /** Vulna is armed and connected, so the rule can fire. */
  live: boolean;
  seed: number;
  /** Bigger points, for a sphere drawn larger than a card's. */
  pointScale?: number;
}

export interface MiniHandle {
  update(params: MiniParams): void;
  /** The rule just fired on a request. */
  fire(): void;
  /** Draw (`true`) or not (`false`: off screen, hidden tab, reduced motion). */
  setRunning(running: boolean): void;
  destroy(): void;
}

const POINTS = 900;
const KIND_INDEX: Record<ModuleKind, number> = {
  latency: 0,
  error: 1,
  drop: 2,
  timeout: 3,
  bandwidth: 4,
  offline: 5,
  mutate: 6,
};

const VERT = /* glsl */ `
attribute vec3 position;
attribute vec4 aRand;
uniform mat4 modelViewMatrix;
uniform mat4 projectionMatrix;
uniform float uTime;
uniform float uKind;
uniform float uFire;
uniform float uFireAge;
uniform vec3 uFireDir;
uniform float uRate;
uniform float uOn;
uniform float uScale;
varying float vA;
varying float vHot;
float hash(float n) { return fract(sin(n) * 43758.5453); }
// Spoke i of n, spread over the sphere like the shell's own points.
vec3 spoke(float i, float n) {
  float y = 1.0 - (i / (n - 1.0)) * 2.0;
  float r = sqrt(max(0.0, 1.0 - y * y));
  float theta = 2.39996323 * i;
  return vec3(cos(theta) * r, y, sin(theta) * r);
}
void main() {
  vec3 p = position;
  float a = 1.0;
  float hot = 0.0;
  // A third of the points lie on spokes from the centre, like filaments.
  float spokePoint = step(aRand.x, 0.32);
  if (spokePoint > 0.5) {
    p = spoke(floor(aRand.z * 56.0), 56.0) * pow(aRand.y, 0.8);
    a = 0.55;
  }
  float breathe = 1.0 + sin(uTime * 0.9 + aRand.y * 6.2831) * 0.015 * uOn;
  p *= breathe;
  if (uKind < 0.5) {
    // latency: a slow wave of lag, and a band that rolls down on a fire
    float lag = sin(uTime * 0.7 + position.y * 3.0) * 0.35 * uOn;
    float c = cos(lag), s = sin(lag);
    p = vec3(c * p.x + s * p.z, p.y, -s * p.x + c * p.z);
    float band = 1.0 - 2.0 * clamp(uFireAge / 1.6, 0.0, 1.0);
    hot = exp(-pow((position.y - band) * 5.0, 2.0)) * step(uFireAge, 1.6) * uOn;
  } else if (uKind < 1.5) {
    // error: a patch bursts outward
    float k = smoothstep(0.55, 1.0, dot(position, uFireDir));
    p += position * k * uFire * (0.35 + aRand.x * 0.5);
    hot = k * min(1.0, uFire * 1.5);
  } else if (uKind < 2.5) {
    // drop: a cap breaks off and falls
    float k = step(0.72, dot(position, uFireDir)) * step(0.3, aRand.z);
    float fall = clamp(uFireAge, 0.0, 1.4);
    p += (uFireDir * 0.4 + vec3(0.0, -1.2, 0.0)) * k * fall * fall * step(uFireAge, 1.4);
    a *= 1.0 - k * smoothstep(0.6, 1.4, uFireAge);
    hot = k * step(uFireAge, 1.4);
  } else if (uKind < 3.5) {
    // timeout: a ring sweeps down and dims what it passed
    float ring = 1.0 - 2.0 * fract(uTime * 0.22 + aRand.w * 0.0);
    float d = position.y - ring;
    a *= mix(1.0, 0.35, step(0.0, d) * uOn);
    hot = exp(-d * d * 60.0) * uOn;
  } else if (uKind < 4.5) {
    // bandwidth: horizontal bands, brighter and dimmer
    a *= mix(1.0, 0.35 + 0.65 * step(0.5, fract(position.y * 5.0 + floor(uTime * 2.0) * 0.2)), uOn);
    hot = uFire * step(0.5, fract(position.y * 5.0)) * 0.6;
  } else if (uKind < 5.5) {
    // offline: the cloud thins and drifts apart
    float spread = uOn * (0.15 + uRate * 0.9 + uFire * 0.4);
    p *= 1.0 + spread * aRand.y;
    p += (aRand.xyz - 0.5) * spread * 0.6;
    a *= step(aRand.z, 0.55 + 0.45 * sin(uTime * 2.3 + aRand.w * 20.0) * uOn + (1.0 - uOn));
    hot = uFire * aRand.x;
  } else {
    // mutate: rows glitch sideways
    float row = floor((position.y + 1.0) * 7.0);
    float slot = floor(uTime * 9.0);
    float g = step(0.78, hash(row * 7.1 + slot * 3.3)) * (0.12 + uFire * 0.35) * uOn;
    p.x += g * (hash(row + slot) - 0.5) * 1.4;
    hot = step(0.001, g) * 0.8 + uFire * 0.3;
  }
  vec4 mv = modelViewMatrix * vec4(p, 1.0);
  gl_Position = projectionMatrix * mv;
  float depth = clamp((-mv.z - 2.6) / 2.0, 0.0, 1.0);
  gl_PointSize = uScale * (1.4 + aRand.w * 2.0) * (1.3 - depth * 0.5) * (1.0 + hot * 0.7);
  vA = a * (0.22 + 0.78 * (1.0 - depth)) * mix(0.4, 1.0, uOn);
  vHot = clamp(hot, 0.0, 1.0);
}`;

const FRAG = /* glsl */ `
precision mediump float;
uniform vec3 uColor;
uniform vec3 uHot;
varying float vA;
varying float vHot;
void main() {
  float d = length(gl_PointCoord - 0.5);
  float a = smoothstep(0.5, 0.06, d) * vA;
  vec3 c = mix(uColor, uHot, vHot);
  gl_FragColor = vec4(c * a, a);
}`;

const CORE_VERT = /* glsl */ `
attribute vec3 position;
uniform mat4 modelViewMatrix;
uniform mat4 projectionMatrix;
uniform float uScale;
uniform float uFire;
uniform float uOn;
varying float vA;
void main() {
  gl_Position = projectionMatrix * modelViewMatrix * vec4(position, 1.0);
  gl_PointSize = uScale * (16.0 + uFire * 14.0);
  vA = mix(0.25, 0.8, uOn) + uFire * 0.4;
}`;

const CORE_FRAG = /* glsl */ `
precision mediump float;
uniform vec3 uColor;
varying float vA;
void main() {
  float d = length(gl_PointCoord - 0.5) * 2.0;
  float a = (exp(-d * 6.0) * 0.7 + exp(-d * 20.0)) * vA;
  gl_FragColor = vec4(mix(uColor, vec3(1.0), 0.5) * a, a);
}`;

interface Mini {
  canvas: HTMLCanvasElement;
  /** WebGL went away; the card shows its still picture instead. */
  onFail: () => void;
  ctx: CanvasRenderingContext2D | null;
  params: MiniParams;
  fires: { t: number; dir: [number, number, number] }[];
  angle: number;
  running: boolean;
  /** Drawn once since it last changed, for still minis. */
  fresh: boolean;
}

interface Uniforms {
  uTime: { value: number };
  uKind: { value: number };
  uFire: { value: number };
  uFireAge: { value: number };
  uFireDir: { value: number[] };
  uRate: { value: number };
  uOn: { value: number };
  uScale: { value: number };
  uColor: { value: number[] };
  uHot: { value: number[] };
}

interface Shared {
  renderer: Renderer;
  camera: Camera;
  scene: Transform;
  mesh: Mesh;
  uniforms: Uniforms;
  minis: Set<Mini>;
  frame: number;
  last: number;
  fpsCap: number;
}

let shared: Shared | null = null;

function setup(): Shared {
  const renderer = new Renderer({
    dpr: sceneDpr(tokenNumber("--gl-dpr-max", 1.75)),
    alpha: true,
    premultipliedAlpha: true,
    antialias: false,
    powerPreference: "low-power",
  });
  const gl = renderer.gl;
  gl.clearColor(0, 0, 0, 0);
  const camera = new Camera(gl, { fov: 30, near: 0.1, far: 20 });
  camera.position.set(0, 0, 4.7);
  const scene = new Transform();
  const uniforms: Uniforms = {
    uTime: { value: 0 },
    uKind: { value: 0 },
    uFire: { value: 0 },
    uFireAge: { value: 9 },
    uFireDir: { value: [0, 1, 0] },
    uRate: { value: 0 },
    uOn: { value: 1 },
    uScale: { value: renderer.dpr },
    uColor: { value: tokenRgb("--gl-shell", "#5fd3df") },
    uHot: { value: tokenRgb("--gl-broken", "#ff6d58") },
  };
  const program = new Program(gl, {
    vertex: VERT,
    fragment: FRAG,
    uniforms,
    transparent: true,
    depthTest: false,
    depthWrite: false,
  });
  program.setBlendFunc(gl.ONE, gl.ONE);
  const mesh = new Mesh(gl, {
    geometry: new Geometry(gl, {
      position: { size: 3, data: fibonacciSphere(POINTS) },
      aRand: { size: 4, data: randoms(POINTS, 3) },
    }),
    program,
    mode: gl.POINTS,
    frustumCulled: false,
  });
  mesh.setParent(scene);
  // A lost context takes every mini with it: each falls back to its still picture.
  renderer.gl.canvas.addEventListener("webglcontextlost", (ev) => {
    ev.preventDefault();
    const s = shared;
    if (!s) return;
    shared = null;
    cancelAnimationFrame(s.frame);
    for (const mini of s.minis) mini.onFail();
    s.minis.clear();
  });
  const core = new Mesh(gl, {
    geometry: new Geometry(gl, { position: { size: 3, data: new Float32Array([0, 0, 0]) } }),
    program: (() => {
      const p = new Program(gl, {
        vertex: CORE_VERT,
        fragment: CORE_FRAG,
        uniforms: {
          uScale: uniforms.uScale,
          uFire: uniforms.uFire,
          uOn: uniforms.uOn,
          uColor: uniforms.uColor,
        },
        transparent: true,
        depthTest: false,
        depthWrite: false,
      });
      p.setBlendFunc(gl.ONE, gl.ONE);
      return p;
    })(),
    mode: gl.POINTS,
    frustumCulled: false,
  });
  core.setParent(scene);
  return {
    renderer,
    camera,
    scene,
    mesh,
    uniforms,
    minis: new Set(),
    frame: 0,
    last: 0,
    fpsCap: tokenNumber("--gl-fps-mini", 30),
  };
}

interface Colors {
  shell: number[];
  safe: number[];
  latency: number[];
  broken: number[];
  mutate: number[];
  pass: number[];
}

const colorsFor = (() => {
  let cache: Colors | null = null;
  return (): Colors =>
    (cache ??= {
      shell: tokenRgb("--gl-shell", "#5fd3df"),
      safe: tokenRgb("--gl-safe", "#9aa0ad"),
      latency: tokenRgb("--gl-latency", "#4fb6d6"),
      broken: tokenRgb("--gl-broken", "#ff6d58"),
      mutate: tokenRgb("--gl-mutate", "#e6f86a"),
      pass: tokenRgb("--gl-pass", "#8ff0f5"),
    });
})();

function draw(s: Shared, mini: Mini, now: number, dt: number): void {
  const w = mini.canvas.clientWidth;
  const h = mini.canvas.clientHeight;
  if (w === 0 || h === 0 || !mini.ctx) return;
  const { renderer, camera, uniforms, mesh } = s;
  if (renderer.width !== w || renderer.height !== h) {
    renderer.setSize(w, h);
    camera.perspective({ aspect: w / h });
  }
  const p = mini.params;
  const colors = colorsFor();
  const on = p.on && p.live;
  const speed = !p.live ? 0 : p.kind === "latency" ? 0.12 : p.kind === "offline" ? 0.05 : 0.3;
  mini.angle += dt * speed * (p.on ? 1 : 0.3);
  // Throttled: the sphere turns in steps.
  const angle = p.kind === "bandwidth" ? Math.floor(mini.angle * 3) / 3 : mini.angle;
  mesh.rotation.y = angle + p.seed * 6;
  mesh.rotation.x = 0.35;
  mini.fires = mini.fires.filter((f) => now - f.t < 10_000);
  let fire = 0;
  for (const f of mini.fires) fire += Math.exp(-(now - f.t) / 700);
  const lastFire = mini.fires.at(-1);
  const u = uniforms;
  u.uTime.value = now / 1000 + p.seed * 10;
  u.uKind.value = KIND_INDEX[p.kind];
  u.uFire.value = Math.min(1.5, fire);
  u.uFireAge.value = lastFire ? (now - lastFire.t) / 1000 : 9;
  u.uFireDir.value = lastFire?.dir ?? [0, 1, 0];
  u.uRate.value = Math.min(1, mini.fires.length / 30);
  u.uOn.value = on ? 1 : 0;
  u.uScale.value = renderer.dpr * (p.pointScale ?? 1);
  u.uColor.value = !on
    ? colors.safe
    : p.kind === "mutate"
      ? colors.mutate
      : p.kind === "latency"
        ? colors.latency
        : colors.shell;
  u.uHot.value = p.kind === "mutate" ? colors.pass : colors.broken;
  renderer.render({ scene: s.scene, camera });
  const src = renderer.gl.canvas;
  const ctx = mini.ctx;
  const dw = Math.round(w * renderer.dpr);
  const dh = Math.round(h * renderer.dpr);
  if (mini.canvas.width !== dw || mini.canvas.height !== dh) {
    mini.canvas.width = dw;
    mini.canvas.height = dh;
  }
  ctx.clearRect(0, 0, dw, dh);
  ctx.drawImage(src, 0, 0, dw, dh, 0, 0, dw, dh);
  mini.fresh = true;
}

function tick(now: number): void {
  const s = shared;
  if (!s) return;
  s.frame = requestAnimationFrame(tick);
  const cap = s.fpsCap;
  if (now - s.last < 1000 / cap - 2) return;
  const dt = s.last === 0 ? 1 / cap : Math.min(0.2, (now - s.last) / 1000);
  s.last = now;
  let any = false;
  for (const mini of s.minis) {
    if (mini.running) {
      any = true;
      draw(s, mini, now, dt);
    } else if (!mini.fresh) {
      draw(s, mini, now, 0);
    }
  }
  if (!any) {
    cancelAnimationFrame(s.frame);
    s.frame = 0;
  }
}

function wake(): void {
  const s = shared;
  if (s && s.frame === 0) {
    s.last = 0;
    s.frame = requestAnimationFrame(tick);
  }
}

export function registerMini(
  canvas: HTMLCanvasElement,
  params: MiniParams,
  onFail: () => void,
): MiniHandle {
  shared ??= setup();
  const s = shared;
  const mini: Mini = {
    canvas,
    onFail,
    ctx: canvas.getContext("2d"),
    params,
    fires: [],
    angle: 0,
    running: false,
    fresh: false,
  };
  s.minis.add(mini);
  wake();
  return {
    update(next) {
      mini.params = next;
      mini.fresh = false;
      wake();
    },
    fire() {
      const t = performance.now();
      const u = Math.random() * 2 - 1;
      const phi = Math.random() * Math.PI * 2;
      const r = Math.sqrt(1 - u * u);
      mini.fires.push({ t, dir: [r * Math.cos(phi), u, r * Math.sin(phi)] });
      if (mini.fires.length > 200) mini.fires.splice(0, mini.fires.length - 200);
      // A still mini (off screen, reduced motion) keeps its picture: redrawn
      // now, it would hold the flare forever.
      if (mini.running) wake();
    },
    setRunning(running) {
      mini.running = running;
      mini.fresh = false;
      wake();
    },
    destroy() {
      if (!s.minis.delete(mini) || shared !== s) return;
      if (s.minis.size === 0) {
        cancelAnimationFrame(s.frame);
        s.renderer.gl.getExtension("WEBGL_lose_context")?.loseContext();
        shared = null;
      }
    },
  };
}
