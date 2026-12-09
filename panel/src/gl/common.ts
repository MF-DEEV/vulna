/** Helpers the particle scenes and their static fallback share. */

/** A small seeded random generator, so a scene looks the same on every load. */
export function mulberry32(seed: number): () => number {
  let a = seed >>> 0;
  return () => {
    a = (a + 0x6d2b79f5) >>> 0;
    let t = a;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

/** `n` points spread evenly over the unit sphere (a Fibonacci lattice), xyz. */
export function fibonacciSphere(n: number): Float32Array {
  const out = new Float32Array(n * 3);
  const golden = Math.PI * (3 - Math.sqrt(5));
  for (let i = 0; i < n; i++) {
    const y = 1 - (i / Math.max(1, n - 1)) * 2;
    const r = Math.sqrt(Math.max(0, 1 - y * y));
    const theta = golden * i;
    out[i * 3] = Math.cos(theta) * r;
    out[i * 3 + 1] = y;
    out[i * 3 + 2] = Math.sin(theta) * r;
  }
  return out;
}

/** `n` vec4s of random numbers in 0..1. */
export function randoms(n: number, seed: number): Float32Array {
  const rand = mulberry32(seed);
  const out = new Float32Array(n * 4);
  for (let i = 0; i < out.length; i++) out[i] = rand();
  return out;
}

let support: boolean | undefined;

/** Whether this browser gives the page a WebGL context at all. */
export function webglAvailable(): boolean {
  if (support !== undefined) return support;
  try {
    const canvas = document.createElement("canvas");
    const gl = canvas.getContext("webgl2") ?? canvas.getContext("webgl");
    support = gl !== null;
    gl?.getExtension("WEBGL_lose_context")?.loseContext();
  } catch {
    support = false;
  }
  return support;
}

/** Device pixels per CSS pixel for a scene, capped to keep the GPU's load down. */
export function sceneDpr(max: number): number {
  return Math.min(max, Math.max(1, window.devicePixelRatio || 1));
}
