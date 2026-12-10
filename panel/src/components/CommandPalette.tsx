import {
  IconAdjustmentsHorizontal,
  IconChevronRight,
  IconDeviceMobile,
  IconDownload,
  IconFileImport,
  IconFileText,
  IconGauge,
  IconLayoutDashboard,
  IconPlayerPause,
  IconPlayerPlay,
  IconPlayerStop,
  IconPower,
  IconRoute,
  IconSearch,
  IconShield,
  IconSparkles,
  IconTimeline,
} from "@tabler/icons-solidjs";
import { createEffect, createMemo, createSignal, For, onCleanup, onMount, Show } from "solid-js";
import { Dynamic } from "solid-js/web";
import type { ModuleKind } from "../bindings/ModuleKind";
import { MODULE_ICON } from "./ui/moduleIcons";
import type { Icon } from "./ui/StatusChip";

export interface Command {
  id: string;
  label: string;
  hint: string;
  disabled?: boolean;
  run: () => void;
}

/** Every word of the query has to appear somewhere in the label or hint. */
export function matchCommands(commands: readonly Command[], query: string): Command[] {
  const words = query.toLowerCase().split(/\s+/).filter(Boolean);
  return commands.filter((c) => {
    if (c.disabled) return false;
    const text = `${c.label} ${c.hint}`.toLowerCase();
    return words.every((w) => text.includes(w));
  });
}

export const isMac = () => /Mac|iPhone|iPad/.test(navigator.platform);

const ICONS: Record<string, Icon> = {
  "scenario-pause": IconPlayerPause,
  "scenario-resume": IconPlayerPlay,
  "scenario-stop": IconPlayerStop,
  arm: IconShield,
  capture: IconFileText,
  motion: IconSparkles,
  har: IconDownload,
  monitor: IconLayoutDashboard,
  device: IconDeviceMobile,
  rack: IconAdjustmentsHorizontal,
  scenarios: IconTimeline,
  tour: IconRoute,
  "import-scenario": IconFileImport,
};

/** An icon for a command, from its id. Decorative: the label says what it does. */
export function commandIcon(id: string): Icon {
  if (Object.hasOwn(ICONS, id)) return ICONS[id] ?? IconChevronRight;
  const kind = id.slice(4);
  if (id.startsWith("add-") && Object.hasOwn(MODULE_ICON, kind))
    return MODULE_ICON[kind as ModuleKind];
  if (id.startsWith("scenario-play-")) return IconPlayerPlay;
  if (id.startsWith("profile-")) return IconGauge;
  if (id.startsWith("toggle-")) return IconPower;
  return IconChevronRight;
}

/**
 * ⌘K / Ctrl+K: a filterable list of actions in a modal dialog. The input is a
 * combobox; arrows move through the results and Enter runs one.
 */
export function CommandPalette(props: {
  commands: Command[];
  /**
   * Receives a function that opens the palette, for a trigger button elsewhere;
   * `query` starts it filtered.
   */
  bindOpen: (open: (query?: string) => void) => void;
}) {
  let dialog!: HTMLDialogElement;
  let input!: HTMLInputElement;
  const [query, setQuery] = createSignal("");
  const [active, setActive] = createSignal(0);

  const results = createMemo(() => matchCommands(props.commands, query()));
  // Results can shrink underneath (a command gets disabled), so keep in range.
  const activeIndex = () => Math.min(active(), Math.max(0, results().length - 1));
  // Keep the highlighted command in view as the arrows move it.
  createEffect(() => {
    const id = results()[activeIndex()]?.id;
    if (id) document.getElementById(`cmd-${id}`)?.scrollIntoView({ block: "nearest" });
  });

  const open = (initial = "") => {
    setQuery(initial);
    setActive(0);
    if (!dialog.open) dialog.showModal();
    input.focus();
  };
  const close = () => {
    dialog.close();
  };
  const run = (command: Command | undefined) => {
    if (!command) return;
    close();
    command.run();
  };

  onMount(() => {
    props.bindOpen(open);
    const onKey = (ev: KeyboardEvent) => {
      if ((ev.metaKey || ev.ctrlKey) && ev.key.toLowerCase() === "k") {
        ev.preventDefault();
        if (dialog.open) close();
        else open();
      }
    };
    window.addEventListener("keydown", onKey);
    onCleanup(() => {
      window.removeEventListener("keydown", onKey);
    });
  });

  const onInputKey = (ev: KeyboardEvent) => {
    const count = results().length;
    if (ev.key === "ArrowDown") setActive((i) => (count === 0 ? 0 : (i + 1) % count));
    else if (ev.key === "ArrowUp") setActive((i) => (count === 0 ? 0 : (i - 1 + count) % count));
    else if (ev.key === "Enter") run(results()[activeIndex()]);
    else return;
    ev.preventDefault();
  };

  return (
    <>
      <dialog
        ref={dialog}
        class="palette"
        aria-label="Commands"
        onClick={(ev) => {
          // A click on the backdrop lands on the dialog element itself.
          if (ev.target === dialog) close();
        }}
      >
        {/* A click beside the input (the icon, the esc cap) keeps typing in it. */}
        <div
          class="palette-search"
          onMouseDown={(ev) => {
            if (ev.target === input) return;
            ev.preventDefault();
            input.focus();
          }}
        >
          <IconSearch size={18} strokeWidth={1.5} aria-hidden="true" />
          <input
            ref={input}
            class="mono"
            role="combobox"
            aria-expanded={results().length > 0}
            aria-controls="palette-list"
            aria-autocomplete="list"
            aria-activedescendant={
              results()[activeIndex()] ? `cmd-${results()[activeIndex()]?.id ?? ""}` : undefined
            }
            aria-label="Type a command"
            placeholder="Type a command"
            value={query()}
            onInput={(ev) => {
              setQuery(ev.currentTarget.value);
              setActive(0);
            }}
            onKeyDown={onInputKey}
          />
          <kbd class="palette-esc" aria-hidden="true">
            esc
          </kbd>
        </div>
        {/* Not a Tab stop: the arrows in the input move through it. */}
        <ul id="palette-list" role="listbox" aria-label="Commands" tabIndex={-1}>
          <For each={results()}>
            {(command, i) => (
              <li
                id={`cmd-${command.id}`}
                role="option"
                aria-selected={i() === activeIndex()}
                classList={{ active: i() === activeIndex() }}
                onPointerMove={() => setActive(i())}
                onClick={() => {
                  run(command);
                }}
              >
                <Dynamic
                  component={commandIcon(command.id)}
                  size={16}
                  strokeWidth={1.5}
                  aria-hidden="true"
                  class="palette-i"
                />
                <span class="palette-l">{command.label}</span>
                <span class="lbl">{command.hint}</span>
              </li>
            )}
          </For>
        </ul>
        <Show when={results().length === 0}>
          <p class="palette-empty" role="status">
            No command matches.
          </p>
        </Show>
        <p
          class="palette-keys mono"
          aria-hidden="true"
          onMouseDown={(ev) => {
            ev.preventDefault();
            input.focus();
          }}
        >
          <span>
            <kbd>↑</kbd>
            <kbd>↓</kbd> move
          </span>
          <span>
            <kbd>↵</kbd> run
          </span>
          <span>
            <kbd>esc</kbd> close
          </span>
        </p>
      </dialog>
    </>
  );
}
