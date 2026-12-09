import { createSignal, onMount, Show } from "solid-js";
import type { ImportResult } from "../bindings/ImportResult";
import { api } from "../lib/api";

/** Largest file the dialog reads; a scenario file is a few kilobytes. */
const MAX_FILE_BYTES = 1024 * 1024;

/**
 * A dialog that imports a scenario file: one exported from Vulna, or
 * `[[scenario]]` tables from a vulna.toml, as TOML or JSON. The Rack rules it
 * uses come along in the same step.
 */
export function ImportScenario(props: {
  online: boolean;
  onImported: (result: ImportResult) => void;
  bindOpen: (open: () => void) => void;
}) {
  let dialog!: HTMLDialogElement;
  let textarea!: HTMLTextAreaElement;
  const [text, setText] = createSignal("");
  const [error, setError] = createSignal<string | null>(null);
  /** Vulna refused because an id is taken; a retry can take free ids. */
  const [clash, setClash] = createSignal(false);
  const [busy, setBusy] = createSignal(false);

  const open = () => {
    setError(null);
    setClash(false);
    if (!dialog.open) dialog.showModal();
    textarea.focus();
  };
  onMount(() => {
    props.bindOpen(open);
  });

  const submit = async (rename: boolean) => {
    if (!text().trim()) {
      setError("Pick a file or paste one first.");
      return;
    }
    if (text().length > MAX_FILE_BYTES) {
      setError("That is over 1 MiB; a scenario file is much smaller.");
      return;
    }
    setBusy(true);
    const result = await api.importScenario({ text: text(), ...(rename ? { rename: true } : {}) });
    setBusy(false);
    if (result.ok) {
      setText("");
      setError(null);
      setClash(false);
      dialog.close();
      props.onImported(result.value);
      return;
    }
    setError(result.message);
    // Only a taken id is something new ids can fix.
    setClash(result.status === 409 && (result.field === "id" || result.field === "rules"));
  };

  const read = async (input: HTMLInputElement) => {
    const file = input.files?.[0];
    // Cleared, so picking the same file again reads it again.
    input.value = "";
    if (!file) return;
    if (file.size > MAX_FILE_BYTES) {
      setError("That file is over 1 MiB; a scenario file is much smaller.");
      return;
    }
    setText(await file.text());
    setError(null);
    setClash(false);
  };

  return (
    <dialog
      ref={dialog}
      class="preview import"
      aria-labelledby="import-title"
      aria-describedby="import-hint"
      onClick={(ev) => {
        if (ev.target === dialog) dialog.close();
      }}
    >
      <div class="preview-h">
        <h2 id="import-title" class="disp">
          Import a scenario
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
      <p class="hint" id="import-hint">
        A file exported from Vulna, or a vulna.toml with one [[scenario]], in TOML or JSON. The Rack
        rules it uses come along, switched off; they fire inside their blocks either way. Its other
        settings stay out.
      </p>
      <label class="lbl import-l" for="import-file">
        File
      </label>
      <input
        id="import-file"
        type="file"
        class="mono"
        accept=".toml,.json,application/json,application/toml,text/plain"
        disabled={!props.online}
        onChange={(ev) => void read(ev.currentTarget)}
      />
      <label class="lbl import-l" for="import-text">
        Or paste it
      </label>
      <textarea
        ref={textarea}
        id="import-text"
        class="mono"
        rows={10}
        spellcheck={false}
        value={text()}
        disabled={!props.online}
        aria-describedby={error() ? "import-error" : undefined}
        onInput={(ev) => {
          setText(ev.currentTarget.value);
          setClash(false);
        }}
      />
      <Show when={error()}>
        {(message) => (
          <p class="field-error" role="alert" id="import-error">
            {message()}
          </p>
        )}
      </Show>
      <div class="preview-actions">
        <button
          type="button"
          class="btn"
          disabled={busy() || !props.online}
          onClick={() => void submit(false)}
        >
          Import
        </button>
        <Show when={clash()}>
          <button
            type="button"
            class="btn"
            disabled={busy() || !props.online}
            onClick={() => void submit(true)}
          >
            Import under new ids
          </button>
        </Show>
      </div>
    </dialog>
  );
}
