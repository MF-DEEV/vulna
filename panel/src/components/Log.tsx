import { createVirtualizer } from "@tanstack/solid-virtual";
import { createMemo, createSignal, For, Show } from "solid-js";
import type { RequestEvent } from "../bindings/RequestEvent";
import {
  chaosLabel,
  formatClock,
  formatMs,
  isBroken,
  replacedStatus,
  statusText,
} from "../lib/events";

type Filter = "all" | "broken";

const ROW_HEIGHT = 34;

interface Props {
  events: readonly RequestEvent[];
  selected: RequestEvent | null;
  onSelect: (event: RequestEvent) => void;
}

export function Log(props: Props) {
  let scroller!: HTMLDivElement;
  const [filter, setFilter] = createSignal<Filter>("all");
  const [frozen, setFrozen] = createSignal<readonly RequestEvent[] | null>(null);

  const source = () => frozen() ?? props.events;
  /**
   * Newest first by start time. Events arrive when a request ends, so a slow one
   * lands after faster requests that started later.
   */
  const rows = createMemo(() => {
    const brokenOnly = filter() === "broken";
    return source()
      .filter((e) => !brokenOnly || isBroken(e))
      .sort((a, b) => b.started_at_ms - a.started_at_ms || b.seq - a.seq);
  });

  const virtualizer = createVirtualizer({
    get count() {
      return rows().length;
    },
    getScrollElement: () => scroller,
    estimateSize: () => ROW_HEIGHT,
    getItemKey: (index) => rows()[index]?.seq ?? index,
    overscan: 12,
  });

  // Render the virtual window keyed by the events themselves, so a row's DOM (and
  // its focus) stays with its request when new traffic shifts the indices.
  const windowRows = createMemo(() => {
    const list = rows();
    return virtualizer
      .getVirtualItems()
      .map((item) => list[item.index])
      .filter((e): e is RequestEvent => e !== undefined);
  });
  const offsets = createMemo(() => {
    const list = rows();
    const map = new Map<number, number>();
    for (const item of virtualizer.getVirtualItems()) {
      const e = list[item.index];
      if (e) map.set(e.seq, item.start);
    }
    return map;
  });

  const toggleFreeze = () => setFrozen((f) => (f ? null : [...props.events]));

  const move = (delta: number) => {
    const list = rows();
    if (list.length === 0) return;
    const current = props.selected ? list.findIndex((e) => e.seq === props.selected?.seq) : -1;
    const next = Math.min(list.length - 1, Math.max(0, current === -1 ? 0 : current + delta));
    const target = list[next];
    if (!target) return;
    props.onSelect(target);
    virtualizer.scrollToIndex(next, { align: "auto" });
    requestAnimationFrame(() => {
      scroller.querySelector<HTMLButtonElement>(`[data-seq="${String(target.seq)}"]`)?.focus();
    });
  };

  const onKeyDown = (ev: KeyboardEvent) => {
    if (ev.key === "ArrowDown") move(1);
    else if (ev.key === "ArrowUp") move(-1);
    else return;
    ev.preventDefault();
  };

  return (
    <div class="log">
      <div class="log-bar" role="toolbar" aria-label="Log filters">
        <button class="chip" aria-pressed={filter() === "all"} onClick={() => setFilter("all")}>
          All
        </button>
        <button
          class="chip"
          aria-pressed={filter() === "broken"}
          onClick={() => setFilter("broken")}
        >
          Broken only
        </button>
        <button class="chip" aria-pressed={frozen() !== null} onClick={toggleFreeze}>
          {frozen() ? "Frozen" : "Freeze"}
        </button>
        <span class="count" aria-live="polite">
          {rows().length} {rows().length === 1 ? "request" : "requests"}
          {frozen() ? ", frozen" : ""}
        </span>
      </div>
      <div class="rows-head lbl" aria-hidden="true">
        <span class="c-t">Time</span>
        <span>Method</span>
        <span>Path</span>
        <span>Status</span>
        <span class="c-ms">Took</span>
        <span>Chaos</span>
      </div>
      <div class="rows" ref={scroller} onKeyDown={onKeyDown}>
        <Show
          when={rows().length > 0}
          fallback={
            <p class="rows-empty">
              {filter() === "broken"
                ? "Nothing broken yet. Arm Vulna and add a rule to see requests here."
                : "No requests yet. Point your app at the proxy and they show up here."}
            </p>
          }
        >
          <div
            class="rows-inner"
            role="list"
            aria-label="Requests, newest first"
            style={{ height: `${String(virtualizer.getTotalSize())}px` }}
          >
            <For each={windowRows()}>
              {(ev) => (
                <div
                  role="listitem"
                  class="row-slot"
                  style={{ transform: `translateY(${String(offsets().get(ev.seq) ?? 0)}px)` }}
                >
                  <button
                    class="row"
                    classList={{ hit: isBroken(ev), sel: props.selected?.seq === ev.seq }}
                    aria-current={props.selected?.seq === ev.seq ? "true" : undefined}
                    data-seq={ev.seq}
                    onClick={() => {
                      props.onSelect(ev);
                    }}
                  >
                    <span class="t">{formatClock(ev.started_at_ms)}</span>
                    <span>{ev.method}</span>
                    <span class="p">{ev.path}</span>
                    <span class="st">
                      <Show when={replacedStatus(ev)}>
                        {(orig) => (
                          <>
                            <s class="orig">{orig()}</s>{" "}
                          </>
                        )}
                      </Show>
                      {statusText(ev)}
                    </span>
                    <span class="ms">{formatMs(ev.total_ms)}</span>
                    <Show when={isBroken(ev)} fallback={<span class="pass">{chaosLabel(ev)}</span>}>
                      <span class="tag">{chaosLabel(ev)}</span>
                    </Show>
                  </button>
                </div>
              )}
            </For>
          </div>
        </Show>
      </div>
    </div>
  );
}
