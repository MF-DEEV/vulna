import { createEffect, createMemo, createSignal, on, Show } from "solid-js";
import { msToSeconds, secondsToMs } from "../lib/timeline";

/**
 * A label and a text input for a time in seconds (`12.5`), stored in
 * milliseconds. Empty means "not set" when `optional`. Input it can't take is
 * refused on the spot and the field goes back to the saved value.
 */
export function TimeField(props: {
  id: string;
  label: string;
  /** Accessible name, e.g. "Block 2 start". */
  name: string;
  hint?: string;
  placeholder?: string;
  value: number | undefined;
  optional?: boolean;
  min?: number;
  max: number;
  disabled: boolean;
  /** What the field belongs to; a refused input's message goes when it changes. */
  owner?: string;
  /** Id of the server's error for this field, when there is one. */
  serverError?: string | undefined;
  onCommit: (ms: number | undefined) => void;
}) {
  const [error, setError] = createSignal<string | null>(null);
  // A memo, so an update that leaves the owner as it was keeps the message.
  const owner = createMemo(() => props.owner);
  createEffect(on(owner, () => setError(null), { defer: true }));
  const shown = () => (props.value === undefined ? "" : msToSeconds(props.value));
  const commit = (input: HTMLInputElement) => {
    setError(null);
    const text = input.value.trim();
    if (text === "" && props.optional) {
      if (props.value !== undefined) props.onCommit(undefined);
      return;
    }
    const ms = secondsToMs(text);
    const min = props.min ?? 0;
    if (ms === null || ms < min || ms > props.max) {
      input.value = shown();
      setError(
        `A time in seconds from ${msToSeconds(min)} to ${msToSeconds(props.max)}, like 12.5, with up to three decimals.`,
      );
      return;
    }
    input.value = msToSeconds(ms);
    if (ms !== props.value) props.onCommit(ms);
  };
  const describedBy = () =>
    [
      props.hint ? `${props.id}-hint` : undefined,
      props.serverError,
      error() ? `${props.id}-local` : undefined,
    ]
      .filter(Boolean)
      .join(" ") || undefined;

  return (
    <>
      <label class="lbl num-l" for={props.id}>
        {props.label}
      </label>
      <input
        id={props.id}
        class="mono"
        inputmode="decimal"
        autocomplete="off"
        placeholder={props.placeholder}
        value={shown()}
        aria-label={props.name}
        aria-describedby={describedBy()}
        aria-invalid={props.serverError || error() ? "true" : undefined}
        disabled={props.disabled}
        onChange={(ev) => {
          commit(ev.currentTarget);
        }}
        onKeyDown={(ev) => {
          if (ev.key === "Enter") commit(ev.currentTarget);
        }}
      />
      <Show when={props.hint}>
        <p class="hint" id={`${props.id}-hint`}>
          {props.hint}
        </p>
      </Show>
      <Show when={error()}>
        {(message) => (
          <p class="field-error local" role="alert" id={`${props.id}-local`}>
            {message()}
          </p>
        )}
      </Show>
    </>
  );
}
