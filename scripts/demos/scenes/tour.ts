// The first-run tour on `vulna --demo`: the card on each step, and "Show me"
// letting the tour's own cursor arm Vulna, switch a rule on, open a broken
// request, start Chromium and play a scenario, ending with undo.
import type { PanelScene } from "../lib/scene.ts";

export const tour: PanelScene = {
  kind: "panel",
  name: "tour",
  about: "the first-run tour on vulna --demo, with Show me on each step that has one",
  stack: "demo",
  tour: true,
  output: { speed: 1.6, width: 960, fps: 7, poster: 14, quality: 65, lossy: 30 },
  run: async (d, { page, action }) => {
    await page.locator(".tour-card").waitFor({ timeout: 15_000 });
    // The demo's own requests fill the Monitor first.
    await page.waitForTimeout(3000);
    await action();
    await d.wait(2600);
    const nextOrFinish = page.getByRole("button", { name: /^(Next|Finish)$/ });
    for (let step = 0; step < 12; step++) {
      const show = page.getByRole("button", { name: "Show me" });
      if (await show.isVisible()) {
        await d.click(show);
        await nextOrFinish.waitFor({ timeout: 30_000 });
        await d.wait(2400);
      } else {
        // The CI card types its run out; give it time.
        const ci = (await page.locator("#tour-title").textContent())?.includes("CI") === true;
        await d.wait(ci ? 6500 : 2600);
      }
      if ((await nextOrFinish.textContent())?.trim() === "Finish") {
        await d.click(page.getByRole("button", { name: "Undo the tour's changes" }));
        await d.wait(1800);
        await d.click(nextOrFinish);
        await d.wait(1500);
        return;
      }
      await d.click(nextOrFinish);
    }
    throw new Error("the tour never reached its last step");
  },
};
