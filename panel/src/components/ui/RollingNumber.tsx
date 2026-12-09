import { Index, Show } from "solid-js";

const DIGITS = ["0", "1", "2", "3", "4", "5", "6", "7", "8", "9"];
/** Characters a rolling number can hold; longer values keep their last ones. */
const WIDTH = 8;

/**
 * A number whose digits roll to their new value, after Animate UI's Sliding
 * Number. Cells are fixed from the right, so the units stay the units when the
 * number grows a digit, and each digit column moves with a CSS transition.
 * Screen readers get the plain text.
 */
export function RollingNumber(props: { value: string; class?: string }) {
  const cells = () => {
    const text = props.value.slice(-WIDTH);
    return Array.from({ length: WIDTH }, (_, i) => text[i - (WIDTH - text.length)] ?? "");
  };
  return (
    <span class={`roll ${props.class ?? ""}`}>
      <span class="sr-only">{props.value}</span>
      <span class="roll-chars" aria-hidden="true">
        <Index each={cells()}>
          {(c) => (
            <Show when={c() !== ""}>
              <Show when={/\d/.test(c())} fallback={<span class="roll-sym">{c()}</span>}>
                <span class="roll-digit">
                  <span class="roll-col" style={{ "--d": c() }}>
                    <Index each={DIGITS}>{(d) => <span>{d()}</span>}</Index>
                  </span>
                </span>
              </Show>
            </Show>
          )}
        </Index>
      </span>
    </span>
  );
}
