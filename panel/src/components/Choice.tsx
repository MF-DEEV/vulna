import { For } from "solid-js";

export interface Option<T> {
  value: T;
  label: string;
}

/**
 * A row of buttons acting as a radio group: one Tab stop, arrows move the
 * choice (and pick it), as with native radios.
 */
export function Choice<T extends string | number>(props: {
  label: string;
  options: readonly Option<T>[];
  value: T;
  disabled: boolean;
  describedBy?: string | undefined;
  onPick: (value: T) => void;
}) {
  const index = () => props.options.findIndex((o) => o.value === props.value);
  return (
    <div
      class="seg"
      role="radiogroup"
      aria-label={props.label}
      aria-describedby={props.describedBy}
      onKeyDown={(ev) => {
        const delta: Record<string, number> = {
          ArrowRight: 1,
          ArrowDown: 1,
          ArrowLeft: -1,
          ArrowUp: -1,
        };
        const step = delta[ev.key];
        const n = props.options.length;
        if (step === undefined || n === 0) return;
        ev.preventDefault();
        const next = props.options[(Math.max(index(), 0) + step + n) % n];
        if (!next) return;
        props.onPick(next.value);
        // Captured now: with delegated events `currentTarget` changes later.
        const group = ev.currentTarget as HTMLElement;
        const at = props.options.indexOf(next);
        requestAnimationFrame(() => {
          group.querySelectorAll<HTMLElement>("[role=radio]")[at]?.focus();
        });
      }}
    >
      <For each={props.options}>
        {(option) => (
          <button
            type="button"
            role="radio"
            aria-checked={props.value === option.value}
            tabIndex={props.value === option.value ? 0 : -1}
            disabled={props.disabled}
            onClick={() => {
              props.onPick(option.value);
            }}
          >
            {option.label}
          </button>
        )}
      </For>
    </div>
  );
}
