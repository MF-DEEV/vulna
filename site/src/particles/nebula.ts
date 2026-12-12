// The sky behind the page: a dark nebula and faint stars, drawn in a shader
// at low resolution (it is soft anyway) on a canvas fixed behind everything.
// Each section has a sky of its own (presets.ts); between two sections the
// two skies blend as the page scrolls.

import { Mesh, Program, Renderer, Triangle } from "ogl";

import type { Rgb } from "./shapes.ts";
import type { Sky } from "./presets.ts";

const VERT = /* glsl */ `
attribute vec2 position;
void main() { gl_Position = vec4(position, 0.0, 1.0); }
`;

const FRAG = /* glsl */ `
precision highp float;
uniform vec2 uRes;
uniform float uTime;
uniform vec3 uBase;
uniform vec3 uBody;
uniform vec3 uGlow;
uniform float uDensity;
uniform float uWarp;
uniform vec2 uFocus;
uniform float uStars;
uniform vec2 uSeed;
uniform float uDrift;

float hash(vec2 p) {
  p = fract(p * vec2(123.34, 456.21));
  p += dot(p, p + 45.32);
  return fract(p.x * p.y);
}

float noise(vec2 p) {
  vec2 i = floor(p);
  vec2 f = fract(p);
  vec2 u = f * f * (3.0 - 2.0 * f);
  return mix(mix(hash(i), hash(i + vec2(1.0, 0.0)), u.x),
             mix(hash(i + vec2(0.0, 1.0)), hash(i + vec2(1.0, 1.0)), u.x), u.y);
}

float fbm(vec2 p) {
  float v = 0.0;
  float a = 0.5;
  mat2 m = mat2(1.6, 1.2, -1.2, 1.6);
  for (int i = 0; i < 4; i++) {
    v += a * noise(p);
    p = m * p;
    a *= 0.5;
  }
  return v;
}

void main() {
  vec2 uv = gl_FragCoord.xy / uRes;
  float aspect = uRes.x / uRes.y;
  vec2 p = vec2(uv.x * aspect, uv.y) * 2.1 + uSeed + vec2(0.0, uDrift);
  // Domain-warped noise: noise bent by noise.
  vec2 q = vec2(fbm(p + uTime * 0.012), fbm(p + vec2(5.2, 1.3) - uTime * 0.01));
  float n = fbm(p + uWarp * 1.4 * q + vec2(1.7, 9.2));

  vec2 focus = vec2(uFocus.x * aspect, 1.0 - uFocus.y);
  float near = 1.0 - smoothstep(0.0, 0.95, distance(vec2(uv.x * aspect, uv.y), focus));
  float cloud = smoothstep(0.5 - 0.22 * uDensity, 0.98, n) * (0.2 + 0.8 * near) * uDensity;

  vec3 col = uBase;
  col += uBody * (cloud * 1.5 + 0.18 * near * uDensity);
  col += uGlow * pow(cloud, 2.2) * 3.2;

  float h = hash(floor(gl_FragCoord.xy) + uSeed * 31.0);
  float star = step(1.0 - 0.0022 * uStars, h) * (0.35 + 0.65 * hash(floor(gl_FragCoord.xy) + 7.7));
  col += vec3(0.78, 0.88, 0.92) * star * (0.32 + 0.12 * sin(uTime * 1.6 + h * 60.0));

  // Darker at the edges, and never bright enough to fight the text.
  col *= 1.0 - 0.38 * smoothstep(0.45, 1.25, length((uv - 0.5) * vec2(aspect, 1.0)) * 1.2);
  gl_FragColor = vec4(min(col, vec3(0.2)), 1.0);
}
`;

export interface NebulaState {
  body: Rgb;
  glow: Rgb;
  density: number;
  warp: number;
  focus: readonly [number, number];
  stars: number;
  seed: readonly [number, number];
}

/** A sky's numbers, with its tints turned into colours. */
export function resolveSky(sky: Sky, color: (token: string) => Rgb): NebulaState {
  const tint = ([token, k]: readonly [string, number]): Rgb => {
    const [r, g, b] = color(token);
    return [r * k, g * k, b * k];
  };
  return { ...sky, body: tint(sky.body), glow: tint(sky.glow) };
}

const lerp = (a: number, b: number, t: number) => a + (b - a) * t;

/** Two skies, `t` of the way from `a` to `b`. */
export function blendSky(a: NebulaState, b: NebulaState, t: number): NebulaState {
  const three = (x: Rgb, y: Rgb): Rgb => [
    lerp(x[0], y[0], t),
    lerp(x[1], y[1], t),
    lerp(x[2], y[2], t),
  ];
  const two = (x: readonly [number, number], y: readonly [number, number]) =>
    [lerp(x[0], y[0], t), lerp(x[1], y[1], t)] as const;
  return {
    body: three(a.body, b.body),
    glow: three(a.glow, b.glow),
    density: lerp(a.density, b.density, t),
    warp: lerp(a.warp, b.warp, t),
    focus: two(a.focus, b.focus),
    stars: lerp(a.stars, b.stars, t),
    seed: two(a.seed, b.seed),
  };
}

export interface Nebula {
  draw(state: NebulaState, time: number, drift: number): void;
  resize(): void;
  destroy(): void;
}

/** The sky is soft, so it is drawn small and scaled up: at most about 400,000 pixels. */
export function skyScale(width: number, height: number): number {
  return Math.min(0.5, Math.sqrt(400_000 / Math.max(1, width * height)));
}

export function createNebula(canvas: HTMLCanvasElement, base: Rgb): Nebula {
  const renderer = new Renderer({
    canvas,
    dpr: skyScale(innerWidth, innerHeight),
    alpha: false,
    antialias: false,
  });
  const gl = renderer.gl;
  const u = {
    uRes: { value: [1, 1] },
    uTime: { value: 0 },
    uBase: { value: [...base] },
    uBody: { value: [0, 0, 0] },
    uGlow: { value: [0, 0, 0] },
    uDensity: { value: 0 },
    uWarp: { value: 1 },
    uFocus: { value: [0.5, 0.5] },
    uStars: { value: 0 },
    uSeed: { value: [0, 0] },
    uDrift: { value: 0 },
  };
  const program = new Program(gl, { vertex: VERT, fragment: FRAG, uniforms: u, depthTest: false });
  const mesh = new Mesh(gl, { geometry: new Triangle(gl), program });
  const resize = () => {
    renderer.dpr = skyScale(innerWidth, innerHeight);
    renderer.setSize(innerWidth, innerHeight);
    u.uRes.value = [gl.canvas.width, gl.canvas.height];
  };
  resize();
  return {
    draw(state, time, drift) {
      u.uTime.value = time;
      u.uDrift.value = drift;
      u.uBody.value = [...state.body];
      u.uGlow.value = [...state.glow];
      u.uDensity.value = state.density;
      u.uWarp.value = state.warp;
      u.uFocus.value = [...state.focus];
      u.uStars.value = state.stars;
      u.uSeed.value = [...state.seed];
      renderer.render({ scene: mesh });
    },
    resize,
    destroy() {
      gl.getExtension("WEBGL_lose_context")?.loseContext();
    },
  };
}
