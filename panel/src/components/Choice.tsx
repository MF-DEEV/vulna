import { For, Show } from "solid-js";
import { Dynamic } from "solid-js/web";
import type { Icon } from "./ui/StatusChip";

export interface Option<T> {
  value: T;
  label: string;
  /** Drawn before the label; the label names the option. */
  icon?: Icon;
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
        const key = String(next.value);
        requestAnimationFrame(() => {
          group.querySelector<HTMLElement>(`[data-value="${CSS.escape(key)}"]`)?.focus();
        });
      }}
    >
      {/* Keyed by value, not by option object: callers may rebuild the list on
          every read, and the buttons (and focus) must survive that. */}
      <For each={props.options.map((o) => o.value)}>
        {(value) => (
          <button
            type="button"
            role="radio"
            data-value={String(value)}
            aria-checked={props.value === value}
            tabIndex={props.value === value ? 0 : -1}
            disabled={props.disabled}
            onClick={() => {
              props.onPick(value);
            }}
          >
            <Show when={props.options.find((o) => o.value === value)?.icon}>
              {(icon) => (
                <Dynamic component={icon()} size={16} strokeWidth={1.5} aria-hidden="true" />
              )}
            </Show>
            {props.options.find((o) => o.value === value)?.label ?? String(value)}
          </button>
        )}
      </For>
    </div>
  );
}
