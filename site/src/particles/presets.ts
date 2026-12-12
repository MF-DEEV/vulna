// What each section of the page looks like behind its text: the sky (the
// nebula drawn by nebula.ts) and the shape the particles take there. The keys
// are the sections' ids in page.html, in page order.

/** A colour from the panel's tokens, scaled: ["--accent", 0.1] is a tenth of the accent. */
export type Tint = readonly [token: string, strength: number];

export interface Sky {
  /** The nebula's body. */
  body: Tint;
  /** Its brightest wisps. */
  glow: Tint;
  /** How much of the window the nebula fills, 0..1. */
  density: number;
  /** How twisted its clouds are. */
  warp: number;
  /** Where it is brightest, as fractions of the window (x right, y down). */
  focus: readonly [number, number];
  /** How many faint stars, 0..1. */
  stars: number;
  /** Where in the noise this section's sky comes from. */
  seed: readonly [number, number];
}

export type ShapeName =
  "screen" | "monitor" | "path" | "module" | "signal" | "check" | "saturn" | "stars";

export interface Look {
  sky: Sky;
  shape: ShapeName;
}

export const LOOKS = {
  // Deep space, with a cyan haze where the recording builds itself.
  top: {
    shape: "screen",
    sky: {
      body: ["--accent-deep", 0.85],
      glow: ["--accent", 0.08],
      density: 0.8,
      warp: 1.3,
      focus: [0.72, 0.5],
      stars: 0.7,
      seed: [0, 0],
    },
  },
  // The bright, teal core of a nebula, around the Monitor.
  monitor: {
    shape: "monitor",
    sky: {
      body: ["--accent-mid", 0.55],
      glow: ["--accent", 0.16],
      density: 1,
      warp: 1.7,
      focus: [0.3, 0.55],
      stars: 0.5,
      seed: [3.1, 1.7],
    },
  },
  // Almost empty: the request path crosses open space.
  how: {
    shape: "path",
    sky: {
      body: ["--accent-deep", 0.45],
      glow: ["--accent", 0.04],
      density: 0.35,
      warp: 0.8,
      focus: [0.5, 0.45],
      stars: 1,
      seed: [7.4, 2.2],
    },
  },
  // Red-orange dust: the section where requests break.
  modules: {
    shape: "module",
    sky: {
      body: ["--danger", 0.2],
      glow: ["--danger", 0.07],
      density: 0.75,
      warp: 2,
      focus: [0.18, 0.5],
      stars: 0.6,
      seed: [11.2, 5.3],
    },
  },
  // A cold arm of a galaxy.
  device: {
    shape: "stars",
    sky: {
      body: ["--accent-deep", 0.7],
      glow: ["--fg-2", 0.06],
      density: 0.85,
      warp: 2.4,
      focus: [0.82, 0.3],
      stars: 0.8,
      seed: [2.6, 9.1],
    },
  },
  // A band of aurora, cyan going lime, like a timeline across the sky.
  scenarios: {
    shape: "signal",
    sky: {
      body: ["--accent-deep", 0.8],
      glow: ["--lime", 0.07],
      density: 0.8,
      warp: 1.1,
      focus: [0.5, 0.42],
      stars: 0.5,
      seed: [15.5, 3.3],
    },
  },
  // A dense field of stars and little cloud, quiet behind the panel.
  workflow: {
    shape: "stars",
    sky: {
      body: ["--accent-deep", 0.35],
      glow: ["--accent", 0.03],
      density: 0.3,
      warp: 1,
      focus: [0.25, 0.6],
      stars: 1,
      seed: [21.1, 8.8],
    },
  },
  // Calm and blue-green, where the tests pass.
  ci: {
    shape: "check",
    sky: {
      body: ["--accent-mid", 0.32],
      glow: ["--accent", 0.06],
      density: 0.6,
      warp: 1.4,
      focus: [0.75, 0.35],
      stars: 0.6,
      seed: [5.9, 13.4],
    },
  },
  // The darkest stretch, so the table reads.
  compare: {
    shape: "stars",
    sky: {
      body: ["--accent-deep", 0.25],
      glow: ["--accent", 0.02],
      density: 0.2,
      warp: 1,
      focus: [0.5, 0.5],
      stars: 0.7,
      seed: [30.2, 1.1],
    },
  },
  // Back where it started, around the logo.
  start: {
    shape: "saturn",
    sky: {
      body: ["--accent-deep", 0.85],
      glow: ["--accent", 0.1],
      density: 0.85,
      warp: 1.3,
      focus: [0.7, 0.45],
      stars: 0.8,
      seed: [0.4, 6.6],
    },
  },
} as const satisfies Record<string, Look>;

export type SectionId = keyof typeof LOOKS;

export const SECTIONS = Object.keys(LOOKS) as SectionId[];
