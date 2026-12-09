import { createMemo, createSignal, For, onMount, Show } from "solid-js";
import type { MutationPreview } from "../bindings/MutationPreview";
import { api } from "../lib/api";
import { diffLines } from "../lib/diff";
import { MUTATIONS, type MutateRule } from "../lib/rules";
import { Pane } from "./BodyDiff";

const SAMPLE = `{
  "user": { "id": 19, "name": "Ola Nowak", "plan": "pro", "credits": 120 },
  "tags": ["beta", "mobile"],
  "orders": [{ "id": "o_5512", "total": 129.9, "paid": true }]
}`;

const LABEL = Object.fromEntries(MUTATIONS.map((m) => [m.kind, m.label]));

/**
 * Runs a Mutate module's settings on a sample document and shows before and
 * after, so the settings can be tried without sending traffic.
 */
export function MutatePreview(props: {
  rule: MutateRule;
  /** Prefix for element ids; the rule id by default. */
  domId?: string;
  /** The name in the heading; the rule id by default. */
  label?: string;
  online: boolean;
  /** Pins the seed of a preview on the module, so traffic changes the same way. */
  onKeepSeed: (seed: number) => void;
  bindOpen: (open: () => void) => void;
}) {
  let dialog!: HTMLDialogElement;
  let input!: HTMLTextAreaElement;
  const [sample, setSample] = createSignal(SAMPLE);
  /** The last preview, with the sample it was made from. */
  const [result, setResult] = createSignal<(MutationPreview & { sample: string }) | null>(null);
  const [error, setError] = createSignal<string | null>(null);
  const [busy, setBusy] = createSignal(false);
  const id = () => props.domId ?? props.rule.id;

  const run = async () => {
    setBusy(true);
    const sent = sample();
    const res = await api.previewMutation({
      mutations: props.rule.mutations,
      rate: props.rule.rate,
      ...(props.rule.seed === undefined ? {} : { seed: props.rule.seed }),
      body: sent,
    });
    setBusy(false);
    setResult(res.ok ? { ...res.value, sample: sent } : null);
    setError(res.ok ? null : res.message);
  };

  const open = () => {
    if (!dialog.open) dialog.showModal();
    input.focus();
    void run();
  };
  onMount(() => {
    props.bindOpen(open);
  });

  const diff = createMemo(() => {
    const r = result();
    // Both sides come indented by Vulna, so only real changes differ.
    return r ? diffLines(r.original.split("\n"), r.body.split("\n")) : null;
  });

  return (
    <dialog
      ref={dialog}
      class="preview"
      aria-labelledby={`${id()}-preview-title`}
      onClick={(ev) => {
        if (ev.target === dialog) dialog.close();
      }}
    >
      <div class="preview-h">
        <h2 id={`${id()}-preview-title`} class="disp">
          Preview {props.label ?? props.rule.id}
        </h2>
        <button
          type="button"
          class="btn ghost"
          onClick={() => {
            dialog.close();
          }}
        >
          Close
        </button>
      </div>
      <label class="lbl" for={`${id()}-sample`}>
        Sample JSON
      </label>
      <textarea
        ref={input}
        id={`${id()}-sample`}
        class="mono"
        rows={7}
        spellcheck={false}
        value={sample()}
        onInput={(ev) => setSample(ev.currentTarget.value)}
        aria-describedby={result() && result()?.sample !== sample() ? `${id()}-stale` : undefined}
      />
      <Show when={result() && result()?.sample !== sample()}>
        <p class="hint" id={`${id()}-stale`}>
          The sample changed; press Mutate to see it mutated.
        </p>
      </Show>
      <div class="preview-actions">
        <button
          type="button"
          class="btn"
          disabled={busy() || !props.online}
          onClick={() => void run()}
        >
          {props.rule.seed === undefined ? "Mutate again" : "Mutate"}
        </button>
        <Show when={result() && props.rule.seed === undefined ? result() : null}>
          {(r) => (
            <button
              type="button"
              class="btn ghost"
              disabled={!props.online}
              onClick={() => {
                props.onKeepSeed(r().seed);
              }}
            >
              Keep seed {r().seed}
            </button>
          )}
        </Show>
      </div>
      <Show when={error()}>
        {(message) => (
          <p class="field-error" role="alert">
            {message()}
          </p>
        )}
      </Show>
      <Show when={result()}>
        {(r) => (
          <>
            <p class="note" aria-live="polite">
              {r().report.skipped
                ? `Nothing changed: ${r().report.skipped ?? ""}.`
                : `${String(r().report.total)} ${r().report.total === 1 ? "value" : "values"} changed with seed ${String(r().seed)}.`}
            </p>
            <Show when={r().report.changes.length > 0}>
              <ul class="changes">
                <For each={r().report.changes}>
                  {(c) => (
                    <li>
                      <code>{c.pointer}</code> <span>{LABEL[c.kind]}</span>
                    </li>
                  )}
                </For>
              </ul>
            </Show>
            <Show when={diff()}>
              {(d) => (
                <div class="diff" role="group" aria-label="Sample before and after">
                  <div>
                    <div class="h">
                      <span class="lbl">Before</span>
                    </div>
                    <Pane lines={d().left} empty="Empty" />
                  </div>
                  <div>
                    <div class="h">
                      <span class="lbl">After</span>
                    </div>
                    <Pane lines={d().right} empty="Empty" />
                  </div>
                </div>
              )}
            </Show>
          </>
        )}
      </Show>
    </dialog>
  );
}
