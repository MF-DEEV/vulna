// The panel section on wide screens: the features scroll past on the left
// while their recordings share one spot on the right, and the feature crossing
// the middle of the screen picks which one shows and plays. The others are
// marked data-dormant, so clips.ts keeps them paused. On narrow screens each
// feature shows its own recording under it and none is dormant.

const wide = matchMedia("(min-width: 1000px)");

export function mountShowcase(root: ParentNode = document): void {
  const showcase = root.querySelector<HTMLElement>("[data-showcase]");
  if (!showcase) return;
  const features = [...showcase.querySelectorAll<HTMLElement>("[data-feature]")].map((el) => ({
    copy: el.querySelector<HTMLElement>(".feature-copy"),
    clip: el.querySelector<HTMLElement>("[data-clip]"),
  }));
  let active = 0;

  const apply = () => {
    features.forEach(({ copy, clip }, i) => {
      const on = !wide.matches || i === active;
      copy?.classList.toggle("is-active", wide.matches && i === active);
      clip?.classList.toggle("is-active", wide.matches && i === active);
      if (clip) {
        clip.toggleAttribute("data-dormant", !on);
        clip.inert = !on;
        clip.dispatchEvent(new Event("clip:refresh"));
      }
    });
  };

  const observer = new IntersectionObserver(
    (entries) => {
      for (const entry of entries) {
        if (!entry.isIntersecting) continue;
        const i = features.findIndex((f) => f.copy === entry.target);
        if (i !== -1 && i !== active) {
          active = i;
          apply();
        }
      }
    },
    { rootMargin: "-45% 0px -45% 0px" },
  );
  for (const { copy } of features) if (copy) observer.observe(copy);
  wide.addEventListener("change", apply);
  apply();
}
