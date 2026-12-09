/** What the Rack shows: every module, or only those switched on or off. */
export type RackFilter = "all" | "on" | "off";

/** Whether a rule belongs under a filter, by its own switch. */
export function inFilter(rule: { enabled: boolean }, filter: RackFilter): boolean {
  return filter === "all" || rule.enabled === (filter === "on");
}

/**
 * The ids the Rack lists, in its order. `kept` holds the ids already listed
 * under the same filter: they stay even if their switch no longer matches, so a
 * module switched under On or Off doesn't vanish (with focus) under the
 * pointer. Pass null when the filter has just changed.
 */
export function shownIds(
  rules: readonly { id: string; enabled: boolean }[],
  filter: RackFilter,
  kept: ReadonlySet<string> | null,
): string[] {
  return rules.filter((r) => kept?.has(r.id) === true || inFilter(r, filter)).map((r) => r.id);
}
