/**
 * Where the tour is, as a pure state machine: which step, and what the card
 * is doing on it. The overlay feeds it events and draws what comes out.
 */

/**
 * - `intro`: the card asks "Show me" or "I'll do it".
 * - `showing`: the cursor is doing the step.
 * - `waiting`: the viewer does it; the spotlight waits for the step's check.
 * - `done`: the step's thing has happened.
 */
export type Phase = "intro" | "showing" | "waiting" | "done";

export type TourState =
  | { status: "off" }
  | { status: "on"; index: number; phase: Phase }
  | { status: "finished" }
  | { status: "skipped" };

export type TourEvent =
  | { type: "start"; at?: number }
  | { type: "next" }
  | { type: "back" }
  | { type: "skip" }
  | { type: "finish" }
  | { type: "show" }
  | { type: "try" }
  /** The step's check came true. */
  | { type: "met" }
  /** "Show me" ran out without the check coming true. */
  | { type: "stalled" };

/** What the machine needs to know about the steps. */
export interface StepInfo {
  /** The step has something to do; read-only steps go straight to `done`. */
  actionable: boolean;
}

export const OFF: TourState = { status: "off" };

function enter(index: number, steps: readonly StepInfo[]): TourState {
  const step = steps[index];
  if (!step) return { status: "finished" };
  return { status: "on", index, phase: step.actionable ? "intro" : "done" };
}

export function reduce(state: TourState, event: TourEvent, steps: readonly StepInfo[]): TourState {
  if (event.type === "start") {
    if (steps.length === 0) return { status: "finished" };
    const at = Math.min(Math.max(event.at ?? 0, 0), steps.length - 1);
    return enter(at, steps);
  }
  if (state.status !== "on") return state;
  const { index, phase } = state;
  switch (event.type) {
    case "next":
      // A step being shown finishes first; the cursor is busy.
      if (phase === "showing") return state;
      return index + 1 >= steps.length ? { status: "finished" } : enter(index + 1, steps);
    case "back":
      if (phase === "showing" || index === 0) return state;
      return enter(index - 1, steps);
    case "skip":
      return { status: "skipped" };
    case "finish":
      return { status: "finished" };
    case "show":
      return phase === "intro" || phase === "waiting" ? { ...state, phase: "showing" } : state;
    case "try":
      return phase === "intro" ? { ...state, phase: "waiting" } : state;
    case "met":
      return phase === "done" ? state : { ...state, phase: "done" };
    case "stalled":
      return phase === "showing" ? { ...state, phase: "waiting" } : state;
  }
}

/**
 * Whether a step's check should be watched now. Before "Show me" too: a step
 * the viewer already did (Vulna armed before the tour, say) counts as done.
 */
export function watching(state: TourState): boolean {
  return state.status === "on" && state.phase !== "done";
}
