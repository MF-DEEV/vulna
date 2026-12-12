// The module list: tabs that show one module's recording at a time. Without
// this script every panel shows, one under the other. In a group marked
// data-fade the panels share one spot and cross-fade instead of swapping, and
// the recordings of the panels not shown are marked data-dormant so clips.ts
// keeps them paused. Picking a tab announces it as a "tabs:select" event
// with the tab's data-module, which the particles follow.

export function mountTabs(root: ParentNode = document): void {
  for (const group of root.querySelectorAll<HTMLElement>("[data-tabs]")) {
    const tabs = [...group.querySelectorAll<HTMLButtonElement>('[role="tab"]')];
    const fade = group.hasAttribute("data-fade");
    const panelOf = (tab: HTMLElement) =>
      group.querySelector<HTMLElement>(`#${tab.getAttribute("aria-controls") ?? ""}`);

    const select = (index: number, focus: boolean) => {
      tabs.forEach((tab, i) => {
        const on = i === index;
        tab.setAttribute("aria-selected", String(on));
        tab.tabIndex = on ? 0 : -1;
        const panel = panelOf(tab);
        if (!panel) return;
        if (fade) {
          panel.dataset["on"] = String(on);
          panel.inert = !on;
          for (const clip of panel.querySelectorAll<HTMLElement>("[data-clip]")) {
            clip.toggleAttribute("data-dormant", !on);
            clip.dispatchEvent(new Event("clip:refresh"));
          }
        } else {
          panel.hidden = !on;
        }
      });
      if (focus) tabs[index]?.focus();
      const id = tabs[index]?.dataset["module"];
      if (id !== undefined) {
        group.dispatchEvent(new CustomEvent("tabs:select", { detail: { id }, bubbles: true }));
      }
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
