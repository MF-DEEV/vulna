/**
 * What the browser remembers about the tour: whether it ran to the end or was
 * skipped, or which step it stopped on, and the state to put back after it.
 */
export const STORAGE_KEY = "vulna.tour";

/** What the panel was like before the tour changed it. */
export interface Before {
  /** The Vulna run it was taken from; another run's state is not put back. */
  run: number | null;
  armed: boolean;
  /** Each rule's switch. Undo puts back only these, and only what differs. */
  rules: { id: string; enabled: boolean }[];
  /** Rules the tour added itself (to an empty Rack); undo removes them. */
  added: string[];
  /** The scenario playing then, if one was. */
  playing: string | null;
  /** Whether the Device view's browser ran. */
  browser: boolean;
}

export type Saved =
  | { status: "running"; step: string; before: Before | null }
  | { status: "finished" }
  /** `demo`: skipped under `vulna --demo`. */
  | { status: "skipped"; demo: boolean };

/** Reads what was saved, or `null` on a first visit or unreadable storage. */
export function parseSaved(raw: string | null): Saved | null {
  if (!raw) return null;
  try {
    const value = JSON.parse(raw) as unknown;
    if (typeof value !== "object" || value === null) return null;
    const v = value as Record<string, unknown>;
    if (v["status"] === "finished") return { status: "finished" };
    if (v["status"] === "skipped") return { status: "skipped", demo: v["demo"] === true };
    if (v["status"] === "running" && typeof v["step"] === "string") {
      return { status: "running", step: v["step"], before: parseBefore(v["before"]) };
    }
  } catch {
    // Something else wrote the key; start over.
  }
  return null;
}

function parseBefore(value: unknown): Before | null {
  if (typeof value !== "object" || value === null) return null;
  const v = value as Record<string, unknown>;
  if (typeof v["armed"] !== "boolean" || !Array.isArray(v["rules"])) return null;
  const rules = (v["rules"] as unknown[]).filter(
    (r): r is { id: string; enabled: boolean } =>
      typeof r === "object" &&
      r !== null &&
      typeof (r as Record<string, unknown>)["id"] === "string" &&
      typeof (r as Record<string, unknown>)["enabled"] === "boolean",
  );
  const added = Array.isArray(v["added"])
    ? v["added"].filter((id): id is string => typeof id === "string")
    : [];
  return {
    run: typeof v["run"] === "number" ? v["run"] : null,
    armed: v["armed"],
    rules: rules.map((r) => ({ id: r.id, enabled: r.enabled })),
    added,
    playing: typeof v["playing"] === "string" ? v["playing"] : null,
    browser: v["browser"] === true,
  };
}

export function loadSaved(): Saved | null {
  try {
    return parseSaved(localStorage.getItem(STORAGE_KEY));
  } catch {
    // Private windows and blocked storage: as on a first visit.
    return null;
  }
}

export function save(saved: Saved): void {
  try {
    localStorage.setItem(STORAGE_KEY, JSON.stringify(saved));
  } catch {
    // Blocked storage just forgets; the tour may start again next time.
  }
}

/**
 * Whether the tour starts by itself when the panel opens, and where:
 *
 * - on the first visit;
 * - on the step it stopped at, after a reload;
 * - under `vulna --demo`, until it has run to the end, unless it was skipped
 *   under `--demo` too (the panel's origin is often the same as a real
 *   session's, which may have skipped it).
 *
 * Otherwise it waits for ⌘K.
 */
export function autoStart(saved: Saved | null, demo: boolean): { at: string | null } | null {
  if (saved === null) return { at: null };
  if (saved.status === "running") return { at: saved.step };
  if (demo && saved.status === "skipped" && !saved.demo) return { at: null };
  return null;
}
