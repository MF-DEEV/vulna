import { createEffect, createSignal, on, Show } from "solid-js";

/**
 * A label, a text input for a whole number (empty means "not set") and a hint,
 * laid out for the module's patch grid. Input it can't take is refused on the
 * spot, with the reason, and the field goes back to the saved value.
 */
export function WholeNumberField(props: {
  /** Element id; also the prefix of its hint and error ids. */
  id: string;
  label: string;
  /** Accessible name, e.g. "MUT-01 seed". */
  name: string;
  placeholder: string;
  hint: string;
  /** What the value is, starting the error sentence, e.g. "A seed". */
  noun: string;
  /** Smallest value taken; 0 when absent. */
  min?: number;
  max: number;
  value: number | undefined;
  disabled: boolean;
  /** What the field belongs to; a refused input's message goes when it changes. */
  owner?: string;
  /** Id of the server's error for this field, when there is one. */
  serverError?: string | undefined;
  onCommit: (value: number | undefined) => void;
}) {
  const [error, setError] = createSignal<string | null>(null);
  createEffect(
    on(
      () => props.owner,
      () => setError(null),
      { defer: true },
    ),
  );
  const commit = (input: HTMLInputElement) => {
    const text = input.value.trim();
    setError(null);
    if (text === "") {
      if (props.value !== undefined) props.onCommit(undefined);
      return;
    }
    const value = /^\d+$/.test(text) ? Number(text) : NaN;
    const min = props.min ?? 0;
    if (!Number.isSafeInteger(value) || value < min || value > props.max) {
      input.value = props.value === undefined ? "" : String(props.value);
      setError(`${props.noun} is a whole number from ${String(min)} to ${String(props.max)}.`);
      return;
    }
    // `007` is stored as 7; show it that way.
    input.value = String(value);
    if (value !== props.value) props.onCommit(value);
  };
  const describedBy = () =>
    [`${props.id}-hint`, props.serverError, error() ? `${props.id}-local` : undefined]
      .filter(Boolean)
      .join(" ");

  return (
    <>
      <label class="lbl num-l" for={props.id}>
        {props.label}
      </label>
      <input
        id={props.id}
        class="mono"
        inputmode="numeric"
        autocomplete="off"
        placeholder={props.placeholder}
        value={props.value ?? ""}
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
      <p class="hint" id={`${props.id}-hint`}>
        {props.hint}
      </p>
      <Show when={error()}>
        {(message) => (
          <p class="field-error" role="alert" id={`${props.id}-local`}>
            {message()}
          </p>
        )}
      </Show>
    </>
  );
}
