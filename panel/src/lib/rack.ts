import { createEffect, createMemo, createSignal, onCleanup, type Accessor } from "solid-js";
import type { ModuleKind } from "../bindings/ModuleKind";
import type { RuleConfig } from "../bindings/RuleConfig";
import { api } from "./api";
import { defaultRule, nextId } from "./rules";

/** Which control an error belongs to, so it can be shown right next to it. */
export type Field =
  | "delay"
  | "jitter"
  | "probability"
  | "status"
  | "mutations"
  | "rate"
  | "seed"
  | "mode"
  | "after"
  | "afterBytes"
  | "profile"
  | "downKbps"
  | "upKbps"
  | "latencyMs"
  | "path"
  | "method"
  | "enabled"
  | "remove"
  | "add";

/** Vulna's key names for module settings, as the Rack's controls know them. */
export const MODULE_FIELDS: Record<string, Field> = {
  delay_ms: "delay",
  jitter_ms: "jitter",
  probability: "probability",
  status: "status",
  mutations: "mutations",
  rate: "rate",
  seed: "seed",
  mode: "mode",
  after_ms: "after",
  after_bytes: "afterBytes",
  profile: "profile",
  down_kbps: "downKbps",
  up_kbps: "upKbps",
  latency_ms: "latencyMs",
  path: "path",
  method: "method",
};

export interface FieldError {
  field: Field;
  message: string;
}

/** Continuous controls (fader, knobs) save once the user pauses. */
const SAVE_DELAY_MS = 250;

export interface Rack {
  /** Rules as the panel shows them: server state with unsaved edits on top. */
  rules: Accessor<readonly RuleConfig[]>;
  errorFor: (id: string) => FieldError | undefined;
  addError: Accessor<string | null>;
  pending: (id: string) => boolean;
  /** Edits a rule locally and saves it; `immediate` skips the debounce. */
  edit: (
    id: string,
    field: Field,
    change: (rule: RuleConfig) => RuleConfig,
    immediate?: boolean,
  ) => void;
  toggle: (id: string) => void;
  /** Forgets errors, e.g. after reconnecting, when they may no longer hold. */
  clearErrors: () => void;
  remove: (id: string) => Promise<boolean>;
  add: (kind: ModuleKind) => Promise<string | null>;
}

/**
 * Several fields can go out in one save; when the server names the culprit,
 * show the error there rather than at the last control touched.
 */
export function fieldOf(message: string): Field | null {
  // Skip the "rule `id`: " prefix, an id like `status-api` must not count.
  const m = message.replace(/^rule `[^`]*`: /, "").toLowerCase();
  if (m.includes("path glob")) return "path";
  if (m.includes("mutation")) return "mutations";
  if (m.includes("seed")) return "seed";
  if (m.includes("after_bytes")) return "afterBytes";
  if (m.includes("after_ms")) return "after";
  if (m.includes("down_kbps")) return "downKbps";
  if (m.includes("up_kbps")) return "upKbps";
  if (m.includes("latency_ms")) return "latencyMs";
  if (/\bprofile\b/.test(m)) return "profile";
  if (/\bmode\b/.test(m)) return "mode";
  if (/\brate\b/.test(m)) return "rate";
  if (m.includes("delay_ms")) return "delay";
  if (m.includes("jitter_ms")) return "jitter";
  if (m.includes("probability")) return "probability";
  if (m.includes("status")) return "status";
  if (m.includes("method")) return "method";
  return null;
}

function omit<T>(record: Record<string, T>, key: string): Record<string, T> {
  return Object.fromEntries(Object.entries(record).filter(([k]) => k !== key));
}

export function createRack(server: Accessor<readonly RuleConfig[]>): Rack {
  const [drafts, setDrafts] = createSignal<Record<string, RuleConfig>>({});
  const [errors, setErrors] = createSignal<Record<string, FieldError>>({});
  const [inFlight, setInFlight] = createSignal<Record<string, true>>({});
  const [addError, setAddError] = createSignal<string | null>(null);
  const timers = new Map<string, ReturnType<typeof setTimeout>>();
  const lastField = new Map<string, Field>();
  onCleanup(() => {
    for (const t of timers.values()) clearTimeout(t);
  });

  /**
   * After a successful save the draft stays until the server's copy of the rule
   * changes (our own echo, or a newer edit from elsewhere), so the control
   * doesn't flick back to the old value while the WebSocket message is on its way.
   */
  const settled = new Map<string, string>();
  const settle = (id: string, saved: RuleConfig) => {
    const before = server().find((r) => r.id === id);
    settled.set(id, JSON.stringify(before ?? null));
    setDrafts((d) => ({ ...d, [id]: saved }));
  };
  createEffect(() => {
    const current = new Map(server().map((r) => [r.id, JSON.stringify(r)]));
    for (const [id, before] of settled) {
      if ((current.get(id) ?? "null") !== before) {
        settled.delete(id);
        setDrafts((d) => omit(d, id));
      }
    }
  });

  const rules = createMemo(() => {
    const d = drafts();
    return server().map((r) => d[r.id] ?? r);
  });

  const setError = (id: string, error: FieldError | null) => {
    setErrors((all) => (error ? { ...all, [id]: error } : omit(all, id)));
  };

  /** Rules with an edit waiting for the save in flight to finish. */
  const queued = new Set<string>();

  // One save per rule at a time, so the server applies edits in order.
  const save = async (id: string) => {
    timers.delete(id);
    if (id in inFlight()) {
      queued.add(id);
      return;
    }
    const draft = drafts()[id];
    if (!draft) return;
    setInFlight((f) => ({ ...f, [id]: true }));
    const result = await api.updateRule(id, draft);
    setInFlight((f) => omit(f, id));
    if (queued.delete(id) || drafts()[id] !== draft) {
      // A newer edit arrived while this one was saving; send that one too.
      void save(id);
      return;
    }
    // Either way the controls end up at what Vulna actually runs: the saved
    // rule on success, the previous one on failure, with the reason shown.
    if (result.ok) settle(id, result.value);
    else setDrafts((d) => omit(d, id));
    setError(
      id,
      result.ok
        ? null
        : {
            field:
              (result.field ? MODULE_FIELDS[result.field] : undefined) ??
              fieldOf(result.message) ??
              lastField.get(id) ??
              "enabled",
            message: result.message,
          },
    );
  };

  const edit: Rack["edit"] = (id, field, change, immediate = false) => {
    const current = rules().find((r) => r.id === id);
    if (!current) return;
    settled.delete(id);
    setDrafts((d) => ({ ...d, [id]: change(current) }));
    lastField.set(id, field);
    clearTimeout(timers.get(id));
    if (immediate) void save(id);
    else
      timers.set(
        id,
        setTimeout(() => void save(id), SAVE_DELAY_MS),
      );
  };

  const remove = async (id: string) => {
    clearTimeout(timers.get(id));
    timers.delete(id);
    const result = await api.deleteRule(id);
    // 404: already gone (a second click, or another panel); same outcome.
    // Unsaved edits are dropped either way: the card shows what Vulna runs.
    setDrafts((d) => omit(d, id));
    if (result.ok || result.status === 404) {
      setError(id, null);
      return true;
    }
    setError(id, { field: "remove", message: result.message });
    return false;
  };

  let adding = false;
  /**
   * Adds a module with the next free id. Adds run one at a time, and an id that
   * another panel took in the meantime (409) moves on to the next one.
   */
  const add = async (kind: ModuleKind) => {
    if (adding) return null;
    adding = true;
    try {
      const tried: RuleConfig[] = [];
      for (let attempt = 0; attempt < 5; attempt++) {
        const id = nextId(kind, [...rules(), ...tried]);
        const rule = defaultRule(kind, id);
        const result = await api.createRule(rule);
        if (result.ok) {
          setAddError(null);
          return id;
        }
        // Only "already exists" means the id was taken; any other 409 (say,
        // vulna.toml edited by hand) is the real answer.
        if (result.status !== 409 || !result.message.includes("already exists")) {
          setAddError(result.message);
          return null;
        }
        tried.push(rule);
      }
      setAddError("Could not find a free id for the new module.");
      return null;
    } finally {
      adding = false;
    }
  };

  return {
    rules,
    errorFor: (id) => errors()[id],
    addError,
    pending: (id) => id in inFlight() || (id in drafts() && !settled.has(id)),
    edit,
    clearErrors: () => {
      setErrors({});
      setAddError(null);
    },
    toggle: (id) => {
      edit(id, "enabled", (r) => ({ ...r, enabled: !r.enabled }), true);
    },
    remove,
    add,
  };
}
