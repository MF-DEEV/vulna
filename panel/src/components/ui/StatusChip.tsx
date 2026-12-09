import type { IconProps } from "@tabler/icons-solidjs";
import type { Component } from "solid-js";
import { Dynamic } from "solid-js/web";

export type ChipTone = "on" | "idle" | "fail" | "pick";
export type Icon = Component<IconProps>;

/**
 * A state label in mono capitals with an icon: filled cyan when something is on,
 * grey when idle, outlined red when it fails, lime for what is picked. The text
 * always says the state, so the colour is never the only cue.
 */
export function StatusChip(props: {
  tone: ChipTone;
  label: string;
  icon: Icon;
  /** Spins the icon, for states that are still settling. */
  busy?: boolean;
  class?: string;
  id?: string;
}) {
  return (
    <span
      id={props.id}
      class={`chip-state ${props.class ?? ""}`}
      data-tone={props.tone}
      classList={{ busy: props.busy === true }}
    >
      <Dynamic component={props.icon} size={14} strokeWidth={1.6} aria-hidden="true" />
      <span>{props.label}</span>
    </span>
  );
}
