import type { BrowserContext, Page } from "playwright-core";

import type { Director } from "./director.ts";
import type { Clip, Output } from "./record.ts";
import type { Vulna } from "./stack.ts";

export interface SceneContext {
  page: Page;
  vulna: Vulna;
  context: BrowserContext;
  /**
   * Starts the recording. Everything before it is setup the take doesn't show.
   * Pages passed along are recorded too, for a scene with `panes`.
   */
  action: (others?: Page[]) => Promise<void>;
}

export interface PanelScene {
  kind: "panel";
  name: string;
  /** What the take shows, for `--list`. */
  about: string;
  /**
   * What Vulna breaks: the Halftone shop with its vulna.toml (the default), or
   * `vulna --demo`, which brings its own app, rules and requests.
   */
  stack?: "shop" | "demo";
  /** Extra flags for Vulna. */
  args?: string[];
  env?: Record<string, string>;
  /** Shoppers' requests a second through the proxy, 0 for none. 8 by default, 0 for `demo`. */
  traffic?: number;
  viewport?: { width: number; height: number };
  /** Rewrites the shop's vulna.toml before Vulna starts. */
  config?: (toml: string) => string;
  /**
   * For a take of several pages side by side: the part of each page to keep,
   * the panel's first, and the height they are scaled to.
   */
  panes?: { clips: Clip[]; height: number };
  /** Ready the Vulna before the page opens: rules, ARM, a scenario. */
  setup?: () => Promise<void>;
  /** The page to open, the panel by default. */
  url?: string;
  /**
   * Lets the panel's first-run tour start. Every other take opens the panel
   * as someone who has seen it, so the tour stays out of the way.
   */
  tour?: boolean;
  output: Output;
  run: (d: Director, ctx: SceneContext) => Promise<void>;
  /** Runs after the take, also when it failed: stop devices and the like. */
  cleanup?: () => Promise<void>;
  /** Runs last, once Vulna has stopped too. */
  after?: () => Promise<void>;
}

export interface TapeScene {
  kind: "tape";
  name: string;
  about: string;
  /** The VHS tape in tapes/, which writes out/tapes/<name>.mp4. */
  tape: string;
  /** Whether the tape needs the shop running on its ports. */
  shop?: boolean;
  /** Starts a Vulna in front of the shop too, as the panel scenes do. */
  vulna?: boolean;
  /** Shoppers' requests a second through the proxy while the tape runs. */
  traffic?: number;
  /** Readies that Vulna, after the traffic starts. */
  setup?: () => Promise<void>;
  /** Fills the tape's working folder (DEMO_WORK) before it runs. */
  prepare?: (work: string) => Promise<void>;
  output: Output;
}

export type Scene = PanelScene | TapeScene;
