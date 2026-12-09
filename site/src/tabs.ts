// The module list: tabs that show one module's recording at a time. Without
// this script every panel shows, one under the other.

export function mountTabs(root: ParentNode = document): void {
  for (const group of root.querySelectorAll<HTMLElement>("[data-tabs]")) {
    const tabs = [...group.querySelectorAll<HTMLButtonElement>('[role="tab"]')];
    const panelOf = (tab: HTMLElement) =>
      group.querySelector<HTMLElement>(`#${tab.getAttribute("aria-controls") ?? ""}`);

    const select = (index: number, focus: boolean) => {
      tabs.forEach((tab, i) => {
        const on = i === index;
        tab.setAttribute("aria-selected", String(on));
        tab.tabIndex = on ? 0 : -1;
        const panel = panelOf(tab);
        if (panel) panel.hidden = !on;
      });
      if (focus) tabs[index]?.focus();
    };

    tabs.forEach((tab, i) => {
      tab.addEventListener("click", () => {
        select(i, false);
      });
      tab.addEventListener("keydown", (ev) => {
        const last = tabs.length - 1;
        const next: Record<string, number> = {
          ArrowDown: i === last ? 0 : i + 1,
          ArrowRight: i === last ? 0 : i + 1,
          ArrowUp: i === 0 ? last : i - 1,
          ArrowLeft: i === 0 ? last : i - 1,
          Home: 0,
          End: last,
        };
        const to = next[ev.key];
        if (to === undefined) return;
        ev.preventDefault();
        select(to, true);
      });
    });
    select(0, false);
    group.classList.add("tabs-on");
  }
}
