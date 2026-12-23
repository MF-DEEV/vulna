import { createEffect, createMemo, createSignal, onCleanup, type Accessor } from "solid-js";
import type { ScenarioConfig } from "../bindings/ScenarioConfig";
import { api } from "./api";
import { copyId, nextScenarioId, scenarioLabel } from "./timeline";

/** Why the last save of a scenario was refused, and where. */
export interface SaveError {
  message: string;
  /** The key at fault, as Vulna names it (`duration_ms`, `status`, `name`). */
  field: string | null;
  /** The block at fault, by position from 0. */
  block: number | null;
}

/** Keyboard nudges and knobs save once the user pauses. */
const SAVE_DELAY_MS = 400;

export interface Scenarios {
  /** The user's scenarios as the panel shows them: Vulna's, with unsaved edits on top. */
  list: Accessor<readonly ScenarioConfig[]>;
  errorFor: (id: string) => SaveError | undefined;
  pending: (id: string) => boolean;
  /** Edits a scenario locally and saves it; `immediate` skips the wait. */
  edit: (id: string, change: (s: ScenarioConfig) => ScenarioConfig, immediate?: boolean) => void;
  /** Saves a waiting edit now; resolves once Vulna answered every save of `id`. */
  flush: (id: string) => Promise<void>;
  /** Saves under a new id. Resolves to whether Vulna took it. */
  rename: (id: string, next: string) => Promise<boolean>;
  remove: (id: string) => Promise<boolean>;
  /** A new, empty scenario; resolves to its id. */
  create: () => Promise<string | null>;
  /** A copy of `source` (a preset, say) under a free id; resolves to that id. */
  copy: (source: ScenarioConfig) => Promise<string | null>;
  /** Why the last create or copy failed. */
  createError: Accessor<string | null>;
  clearErrors: () => void;
}

function omit<T>(record: Record<string, T>, key: string): Record<string, T> {
  return Object.fromEntries(Object.entries(record).filter(([k]) => k !== key));
}

export function createScenarios(server: Accessor<readonly ScenarioConfig[]>): Scenarios {
  const [drafts, setDrafts] = createSignal<Record<string, ScenarioConfig>>({});
  const [errors, setErrors] = createSignal<Record<string, SaveError>>({});
  const [inFlight, setInFlight] = createSignal<Record<string, true>>({});
  const [createError, setCreateError] = createSignal<string | null>(null);
  const timers = new Map<string, ReturnType<typeof setTimeout>>();
  const queued = new Set<string>();
  onCleanup(() => {
    for (const t of timers.values()) clearTimeout(t);
  });

  // As in the Rack: a saved draft stays until Vulna's copy changes, so the
  // timeline doesn't jump back while the WebSocket echo is on its way.
  const settled = new Map<string, string>();
  const settle = (id: string, saved: ScenarioConfig) => {
    const before = server().find((s) => s.id === id);
    settled.set(id, JSON.stringify(before ?? null));
    setDrafts((d) => ({ ...d, [id]: saved }));
  };
  // A scenario deleted elsewhere takes its errors along, so a new one under
  // the same id starts clean.
  createEffect(() => {
    const ids = new Set(server().map((s) => s.id));
    const stale = Object.keys(errors()).filter((id) => !ids.has(id));
    if (stale.length > 0)
      setErrors((all) => Object.fromEntries(Object.entries(all).filter(([id]) => ids.has(id))));
  });
  createEffect(() => {
    const current = new Map(server().map((s) => [s.id, JSON.stringify(s)]));
    for (const [id, before] of settled) {
      if ((current.get(id) ?? "null") !== before) {
        settled.delete(id);
        setDrafts((d) => omit(d, id));
      }
    }
  });

  const list = createMemo(() => {
    const d = drafts();
    return server().map((s) => d[s.id] ?? s);
  });

  const setError = (id: string, error: SaveError | null) => {
    setErrors((all) => (error ? { ...all, [id]: error } : omit(all, id)));
  };
  const failure = (r: { message: string; field?: string; block?: number }): SaveError => ({
    message: r.message,
    field: r.field ?? null,
    block: r.block ?? null,
  });

  const save = async (id: string) => {
    timers.delete(id);
    if (id in inFlight()) {
      queued.add(id);
      return;
    }
    const draft = drafts()[id];
    if (!draft) return;
    setInFlight((f) => ({ ...f, [id]: true }));
    const result = await api.updateScenario(id, draft);
    setInFlight((f) => omit(f, id));
    if (queued.delete(id) || drafts()[id] !== draft) {
      void save(id);
      return;
    }
    // Either way the timeline ends up at what Vulna runs.
    if (result.ok) settle(id, result.value);
    else setDrafts((d) => omit(d, id));
    // The block index points into the refused draft. Once that is gone it
    // only names the same block if no block was added or removed.
    const onServer = server().find((s) => s.id === id);
    const aligned = onServer?.block.length === draft.block.length;
    setError(
      id,
      result.ok ? null : { ...failure(result), block: aligned ? (result.block ?? null) : null },
    );
  };

  const edit: Scenarios["edit"] = (id, change, immediate = false) => {
    const current = list().find((s) => s.id === id);
    if (!current) return;
    settled.delete(id);
    setDrafts((d) => ({ ...d, [id]: change(current) }));
    clearTimeout(timers.get(id));
    if (immediate) void save(id);
    else
      timers.set(
        id,
        setTimeout(() => void save(id), SAVE_DELAY_MS),
      );
  };

  /** Saves that are running, or will run right after them. */
  const flush = async (id: string) => {
    if (timers.has(id)) {
      clearTimeout(timers.get(id));
      void save(id);
    }
    while (id in inFlight()) await new Promise((resolve) => setTimeout(resolve, 20));
  };

  const rename = async (id: string, next: string) => {
    const current = list().find((s) => s.id === id);
    if (!current || next === id) return next === id;
    clearTimeout(timers.get(id));
    timers.delete(id);
    const result = await api.updateScenario(id, { ...current, id: next });
    setDrafts((d) => omit(d, id));
    settled.delete(id);
    setError(id, result.ok ? null : failure(result));
    return result.ok;
  };

  const remove = async (id: string) => {
    clearTimeout(timers.get(id));
    timers.delete(id);
    const result = await api.deleteScenario(id);
    setDrafts((d) => omit(d, id));
    if (result.ok || result.status === 404) {
      setError(id, null);
      return true;
    }
    setError(id, failure(result));
    return false;
  };

  let creating = false;
  /** Posts `make(id)` under the next free id, moving on if another panel took it. */
  const post = async (make: (taken: string[]) => ScenarioConfig) => {
    if (creating) return null;
    creating = true;
    try {
      const tried: string[] = [];
      for (let attempt = 0; attempt < 5; attempt++) {
        const scenario = make([...list().map((s) => s.id), ...tried]);
        const result = await api.createScenario(scenario);
        if (result.ok) {
          setCreateError(null);
          return scenario.id;
        }
        if (result.status !== 409 || !result.message.includes("already exists")) {
          setCreateError(result.message);
          return null;
        }
        tried.push(scenario.id);
      }
      setCreateError("Could not find a free id for the scenario.");
      return null;
    } finally {
      creating = false;
    }
  };

  return {
    list,
    errorFor: (id) => errors()[id],
    pending: (id) => id in inFlight() || (id in drafts() && !settled.has(id)),
    edit,
    flush,
    rename,
    remove,
    create: () =>
      post((taken) => ({
        id: nextScenarioId(taken),
        name: "New scenario",
        loop: false,
        block: [],
      })),
    copy: (source) =>
      post((taken) => ({
        ...source,
        id: copyId(source.id, taken),
        name: `${scenarioLabel(source)} (copy)`.slice(0, 80),
      })),
    createError,
    clearErrors: () => {
      setErrors({});
      setCreateError(null);
    },
  };
}
