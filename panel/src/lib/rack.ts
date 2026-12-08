import { createMemo, createSignal, onCleanup, type Accessor } from "solid-js";
import type { ModuleKind } from "../bindings/ModuleKind";
import type { RuleConfig } from "../bindings/RuleConfig";
import { api } from "./api";
import { defaultRule, nextId } from "./rules";

/** Which control an error belongs to, so it can be shown right next to it. */
export type Field =
  "delay" | "jitter" | "probability" | "status" | "path" | "method" | "enabled" | "remove" | "add";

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
  remove: (id: string) => Promise<boolean>;
  add: (kind: ModuleKind) => Promise<string | null>;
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

  const rules = createMemo(() => {
    const d = drafts();
    return server().map((r) => d[r.id] ?? r);
  });

  const setError = (id: string, error: FieldError | null) => {
    setErrors((all) => (error ? { ...all, [id]: error } : omit(all, id)));
  };

  const save = async (id: string) => {
    timers.delete(id);
    const draft = drafts()[id];
    if (!draft) return;
    setInFlight((f) => ({ ...f, [id]: true }));
    const result = await api.updateRule(id, draft);
    setInFlight((f) => omit(f, id));
    // A newer edit may have replaced the draft while this one was saving.
    if (drafts()[id] !== draft) return;
    // Either way the controls go back to what Vulna actually runs: the saved
    // rule on success, the previous one on failure, with the reason shown.
    setDrafts((d) => omit(d, id));
    setError(
      id,
      result.ok ? null : { field: lastField.get(id) ?? "enabled", message: result.message },
    );
  };

  const edit: Rack["edit"] = (id, field, change, immediate = false) => {
    const current = rules().find((r) => r.id === id);
    if (!current) return;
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
    const result = await api.deleteRule(id);
    if (result.ok) {
      setDrafts((d) => omit(d, id));
      setError(id, null);
      return true;
    }
    setError(id, { field: "remove", message: result.message });
    return false;
  };

  const add = async (kind: ModuleKind) => {
    const id = nextId(kind, rules());
    const result = await api.createRule(defaultRule(kind, id));
    if (result.ok) {
      setAddError(null);
      return id;
    }
    setAddError(result.message);
    return null;
  };

  return {
    rules,
    errorFor: (id) => errors()[id],
    addError,
    pending: (id) => id in inFlight() || (id in drafts() && !(id in errors())),
    edit,
    remove,
    add,
  };
}
