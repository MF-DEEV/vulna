import { createVirtualizer, defaultRangeExtractor } from "@tanstack/solid-virtual";
import { createEffect, createMemo, createSignal, For, on, onCleanup, Show } from "solid-js";
import type { RequestEvent } from "../bindings/RequestEvent";
import { harUrl } from "../lib/api";
import {
  chaosLabel,
  formatClock,
  formatMs,
  isFaulty,
  replacedStatus,
  statusText,
} from "../lib/events";

type Filter = "all" | "broken";
export type SelectedBy = "pointer" | "keyboard";

/** Rows are 34 px, and 44 px where fingers pick them (as in the CSS). */
const ROW_HEIGHT = 34;
const TOUCH_ROW_HEIGHT = 44;
const TOUCH_QUERY = "(max-width: 720px), (pointer: coarse)";

interface Props {
  events: readonly RequestEvent[];
  selected: RequestEvent | null;
  onSelect: (event: RequestEvent, by: SelectedBy) => void;
}

const optionId = (seq: number) => `request-${String(seq)}`;

/**
 * The request log, as a listbox: the scroll container holds keyboard focus and
 * points at the active row with `aria-activedescendant`. Rows are virtualized,
 * so moving DOM focus between them would lose it whenever a row scrolls out of
 * the rendered window.
 */
export function Log(props: Props) {
  let scroller!: HTMLDivElement;
  const [filter, setFilter] = createSignal<Filter>("all");
  const [frozen, setFrozen] = createSignal<readonly RequestEvent[] | null>(null);
  // While the list has keyboard focus it stops moving under the cursor.
  const [paused, setPaused] = createSignal<readonly RequestEvent[] | null>(null);

  const source = () => frozen() ?? paused() ?? props.events;
  /**
   * Newest first by start time. Events arrive when a request ends, so a slow one
   * lands after faster requests that started later.
   */
  const rows = createMemo(() => {
    const brokenOnly = filter() === "broken";
    return source()
      .filter((e) => !brokenOnly || isFaulty(e))
      .sort((a, b) => b.started_at_ms - a.started_at_ms || b.seq - a.seq);
  });

  /** The selected row if it is listed, otherwise the first one. */
  const activeIndex = createMemo(() => {
    const list = rows();
    const sel = props.selected;
    const index = sel ? list.findIndex((e) => e.seq === sel.seq) : -1;
    return index === -1 ? (list.length > 0 ? 0 : -1) : index;
  });

  const touchQuery = window.matchMedia(TOUCH_QUERY);
  const [touch, setTouch] = createSignal(touchQuery.matches);
  const onTouchChange = (ev: MediaQueryListEvent) => setTouch(ev.matches);
  touchQuery.addEventListener("change", onTouchChange);
  onCleanup(() => {
    touchQuery.removeEventListener("change", onTouchChange);
  });
  const rowHeight = () => (touch() ? TOUCH_ROW_HEIGHT : ROW_HEIGHT);

  const virtualizer = createVirtualizer({
    get count() {
      return rows().length;
    },
    getScrollElement: () => scroller,
    estimateSize: () => rowHeight(),
    getItemKey: (index) => rows()[index]?.seq ?? index,
    overscan: 12,
    // Keep the active row rendered so `aria-activedescendant` always resolves.
    rangeExtractor: (range) => {
      const indexes = defaultRangeExtractor(range);
      const active = activeIndex();
      if (active >= 0 && !indexes.includes(active)) {
        indexes.push(active);
        indexes.sort((a, b) => a - b);
      }
      return indexes;
    },
  });

  createEffect(
    on(
      rowHeight,
      () => {
        virtualizer.measure();
        // The scroll offset stays in pixels; bring the active row back.
        const active = activeIndex();
        if (active >= 0) virtualizer.scrollToIndex(active, { align: "auto" });
      },
      { defer: true },
    ),
  );

  interface Placed {
    event: RequestEvent;
    index: number;
    start: number;
  }
  const windowRows = createMemo(() => {
    const list = rows();
    const out: Placed[] = [];
    for (const item of virtualizer.getVirtualItems()) {
      const event = list[item.index];
      if (event) out.push({ event, index: item.index, start: item.start });
    }
    return out;
  });
  // Rendered keyed by event identity, so a row's DOM stays with its request.
  const placement = createMemo(() => new Map(windowRows().map((r) => [r.event.seq, r])));
  const windowEvents = createMemo(() => windowRows().map((r) => r.event));

  const toggleFreeze = () => setFrozen((f) => (f ? null : [...props.events]));

  const goTo = (index: number) => {
    const list = rows();
    const target = Math.min(list.length - 1, Math.max(0, index));
    const event = list[target];
    if (!event) return;
    props.onSelect(event, "keyboard");
    virtualizer.scrollToIndex(target, { align: "auto" });
  };

  const onKeyDown = (ev: KeyboardEvent) => {
    const page = Math.max(1, Math.floor(scroller.clientHeight / rowHeight()) - 1);
    // With nothing selected yet, the first move selects the active (top) row.
    const selected = rows()[activeIndex()]?.seq === props.selected?.seq;
    const current = selected ? activeIndex() : activeIndex() - (ev.key === "ArrowDown" ? 1 : 0);
    switch (ev.key) {
      case "ArrowDown":
        goTo(current + 1);
        break;
      case "ArrowUp":
        goTo(current - 1);
        break;
      case "PageDown":
        goTo(current + page);
        break;
      case "PageUp":
        goTo(current - page);
        break;
      case "Home":
        goTo(0);
        break;
      case "End":
        goTo(rows().length - 1);
        break;
      default:
        return;
    }
    ev.preventDefault();
  };

  // Pause only for keyboard focus; a mouse click should not stop the stream.
  const onFocus = () => {
    if (scroller.matches(":focus-visible") && !paused()) setPaused([...props.events]);
  };
  const onBlur = () => {
    setPaused(null);
  };

  const activeSeq = () => rows()[activeIndex()]?.seq;

  return (
    <div class="log">
      <div class="log-bar" role="toolbar" aria-label="Log tools">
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
          Freeze
        </button>
        <span class="count">
          {rows().length} {rows().length === 1 ? "request" : "requests"}
          {frozen() ? ", frozen" : paused() ? ", paused while you browse" : ""}
        </span>
        <a
          class="chip"
          href={harUrl(filter() === "broken")}
          download=""
          title={
            filter() === "broken"
              ? "Download the broken requests in Vulna's log as a HAR file"
              : "Download every request in Vulna's log as a HAR file"
          }
        >
          Export HAR
        </a>
      </div>
      <div class="rows-head lbl" aria-hidden="true">
        <span class="c-t">Time</span>
        <span>Method</span>
        <span>Path</span>
        <span>Status</span>
        <span class="c-ms">Took</span>
        <span>Chaos</span>
      </div>
      <div
        class="rows"
        ref={scroller}
        role="listbox"
        tabIndex={0}
        aria-label="Requests, newest first. Arrow keys, Page Up, Page Down, Home and End move the selection."
        aria-activedescendant={activeSeq() === undefined ? undefined : optionId(activeSeq() ?? 0)}
        onKeyDown={onKeyDown}
        onFocus={onFocus}
        onBlur={onBlur}
      >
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
            role="presentation"
            style={{ height: `${String(virtualizer.getTotalSize())}px` }}
          >
            <For each={windowEvents()}>
              {(ev) => (
                <div
                  id={optionId(ev.seq)}
                  role="option"
                  aria-selected={props.selected?.seq === ev.seq}
                  aria-setsize={rows().length}
                  aria-posinset={(placement().get(ev.seq)?.index ?? 0) + 1}
                  class="row"
                  classList={{
                    hit: isFaulty(ev),
                    sel: props.selected?.seq === ev.seq,
                    active: activeSeq() === ev.seq,
                  }}
                  style={{
                    transform: `translateY(${String(placement().get(ev.seq)?.start ?? 0)}px)`,
                  }}
                  onClick={() => {
                    props.onSelect(ev, "pointer");
                  }}
                >
                  <span class="t">{formatClock(ev.started_at_ms)}</span>
                  <span>{ev.method}</span>
                  <span class="p">{ev.path}</span>
                  <span class="st">
                    <Show when={replacedStatus(ev)}>
                      {(orig) => (
                        <>
                          <span class="sr-only">upstream sent </span>
                          <s class="orig">{orig()}</s>
                          <span class="sr-only">, app got</span>{" "}
                        </>
                      )}
                    </Show>
                    {statusText(ev)}
                  </span>
                  <span class="ms">{formatMs(ev.total_ms)}</span>
                  <Show when={isFaulty(ev)} fallback={<span class="pass">{chaosLabel(ev)}</span>}>
                    <span class="tag">{chaosLabel(ev)}</span>
                  </Show>
                </div>
              )}
            </For>
          </div>
        </Show>
      </div>
    </div>
  );
}
