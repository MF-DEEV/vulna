// Drives a page the way a person would, with a visible pointer, and records
// it. Headless Chromium paints no pointer, so a small one is drawn into the
// page and moved along with the real mouse.
import type { BrowserContext, Locator, Page } from "playwright-core";

export interface Point {
  x: number;
  y: number;
}

export type Target = Locator | Point;

const CURSOR_SCRIPT = `(() => {
  if (window !== window.top) return;
  const install = () => {
    if (document.getElementById("__demo-cursor")) return;
    const style = document.createElement("style");
    style.textContent = \`
      #__demo-cursor { position: fixed; left: 0; top: 0; width: 22px; height: 26px; z-index: 2147483647;
        pointer-events: none; transform: translate(-100px, -100px); will-change: transform; }
      #__demo-cursor svg { display: block; filter: drop-shadow(0 1px 2px rgba(0,0,0,.6)); transition: transform 90ms ease-out; transform-origin: 3px 3px; }
      #__demo-cursor.down svg { transform: scale(.86); }
      .__demo-ripple { position: fixed; width: 34px; height: 34px; margin: -17px 0 0 -17px; border-radius: 50%;
        border: 2px solid rgba(255,255,255,.85); pointer-events: none; z-index: 2147483646;
        animation: __demo-ripple 420ms ease-out forwards; }
      @keyframes __demo-ripple { from { transform: scale(.3); opacity: 1 } to { transform: scale(1.25); opacity: 0 } }
      #__demo-keys { position: fixed; left: 50%; bottom: 28px; transform: translateX(-50%); z-index: 2147483647;
        pointer-events: none; display: none; gap: 6px; font: 600 18px/1 ui-monospace, Menlo, monospace; }
      #__demo-keys span { background: rgba(20,22,26,.92); color: #fff; border: 1px solid rgba(255,255,255,.35);
        border-radius: 7px; padding: 9px 13px; box-shadow: 0 4px 16px rgba(0,0,0,.5); }
    \`;
    document.documentElement.appendChild(style);
    const c = document.createElement("div");
    c.id = "__demo-cursor";
    c.innerHTML = '<svg width="22" height="26" viewBox="0 0 22 26"><path d="M3 2 L3 21 L8 16.5 L11.5 24 L14.8 22.5 L11.4 15.2 L18 15.2 Z" fill="#fff" stroke="#111" stroke-width="1.4" stroke-linejoin="round"/></svg>';
    document.documentElement.appendChild(c);
    const k = document.createElement("div");
    k.id = "__demo-keys";
    document.documentElement.appendChild(k);
    window.__demoCursor = (x, y, down) => {
      c.style.transform = "translate(" + (x - 3) + "px," + (y - 3) + "px)";
      c.classList.toggle("down", !!down);
    };
    window.__demoRipple = (x, y) => {
      const r = document.createElement("div");
      r.className = "__demo-ripple";
      r.style.left = x + "px";
      r.style.top = y + "px";
      document.documentElement.appendChild(r);
      setTimeout(() => r.remove(), 500);
    };
    window.__demoKeys = (keys) => {
      k.innerHTML = "";
      for (const key of keys) {
        const s = document.createElement("span");
        s.textContent = key;
        k.appendChild(s);
      }
      k.style.display = keys.length ? "flex" : "none";
    };
  };
  if (document.documentElement) install();
  document.addEventListener("DOMContentLoaded", install);
})();`;

export async function installCursor(context: BrowserContext): Promise<void> {
  await context.addInitScript({ content: CURSOR_SCRIPT });
}

const ease = (t: number) => (t < 0.5 ? 4 * t * t * t : 1 - (-2 * t + 2) ** 3 / 2);

export class Director {
  private at: Point = { x: -50, y: -50 };
  private down = false;

  readonly page: Page;

  constructor(page: Page) {
    this.page = page;
  }

  async pointAt(target: Target, dx = 0.5, dy = 0.5): Promise<Point> {
    if ("x" in target) return target;
    await target.waitFor({ state: "visible", timeout: 15_000 });
    await target.scrollIntoViewIfNeeded();
    const box = await target.boundingBox();
    if (box === null) throw new Error(`no box for ${target.toString()}`);
    return { x: box.x + box.width * dx, y: box.y + box.height * dy };
  }

  private async show(p: Point): Promise<void> {
    await this.page.evaluate(
      ([x, y, down]) => {
        (
          window as unknown as { __demoCursor?: (x: number, y: number, d: boolean) => void }
        ).__demoCursor?.(x, y, down);
      },
      [p.x, p.y, this.down] as const,
    );
  }

  /** Puts the pointer somewhere without moving it there. */
  async place(p: Point): Promise<void> {
    this.at = p;
    await this.page.mouse.move(p.x, p.y);
    await this.show(p);
  }

  async move(target: Target, ms = 550, dx = 0.5, dy = 0.5): Promise<Point> {
    const to = await this.pointAt(target, dx, dy);
    const from = this.at;
    const steps = Math.max(2, Math.round(ms / 16));
    const start = performance.now();
    for (let i = 1; i <= steps; i++) {
      const t = ease(i / steps);
      const p = { x: from.x + (to.x - from.x) * t, y: from.y + (to.y - from.y) * t };
      await this.page.mouse.move(p.x, p.y);
      await this.show(p);
      const due = start + (ms * i) / steps;
      const wait = due - performance.now();
      if (wait > 0) await this.page.waitForTimeout(wait);
    }
    this.at = to;
    return to;
  }

  async click(target: Target, opts: { ms?: number; dx?: number; dy?: number } = {}): Promise<void> {
    const p = await this.move(target, opts.ms ?? 550, opts.dx, opts.dy);
    await this.page.waitForTimeout(120);
    this.down = true;
    await this.show(p);
    await this.page.evaluate(
      ([x, y]) => {
        (window as unknown as { __demoRipple?: (x: number, y: number) => void }).__demoRipple?.(
          x,
          y,
        );
      },
      [p.x, p.y] as const,
    );
    await this.page.mouse.down();
    await this.page.waitForTimeout(90);
    await this.page.mouse.up();
    this.down = false;
    await this.show(p);
    await this.page.waitForTimeout(250);
  }

  /** Presses, moves and releases, for knobs, faders, blocks and the sphere. */
  async drag(from: Target, to: Target | ((p: Point) => Point), ms = 900): Promise<void> {
    const start = await this.move(from);
    await this.page.waitForTimeout(150);
    this.down = true;
    await this.show(start);
    await this.page.mouse.down();
    const end = typeof to === "function" ? to(start) : await this.pointAt(to);
    await this.move(end, ms);
    await this.page.waitForTimeout(120);
    await this.page.mouse.up();
    this.down = false;
    await this.show(end);
    await this.page.waitForTimeout(200);
  }

  async wheel(dy: number, steps = 6): Promise<void> {
    for (let i = 0; i < steps; i++) {
      await this.page.mouse.wheel(0, dy / steps);
      await this.page.waitForTimeout(40);
    }
  }

  async type(text: string, delay = 70): Promise<void> {
    await this.page.keyboard.type(text, { delay });
  }

  /** Shows the keys on screen while pressing them, such as `["⌘", "K"]` for `Meta+K`. */
  async keys(label: string[], combo: string, hold = 900): Promise<void> {
    await this.page.evaluate((keys) => {
      (window as unknown as { __demoKeys?: (k: string[]) => void }).__demoKeys?.(keys);
    }, label);
    await this.page.waitForTimeout(250);
    await this.page.keyboard.press(combo);
    await this.page.waitForTimeout(hold);
    await this.page.evaluate(() => {
      (window as unknown as { __demoKeys?: (k: string[]) => void }).__demoKeys?.([]);
    });
  }

  async wait(ms: number): Promise<void> {
    await this.page.waitForTimeout(ms);
  }
}
