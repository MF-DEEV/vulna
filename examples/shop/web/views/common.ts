import { type Child, h } from "../dom.ts";
import type { Problem } from "../http.ts";

export interface Context {
  params: string[];
  /** Aborted when the user leaves the page. */
  signal: AbortSignal;
  api: (path: string) => string;
  navigate: (path: string) => void;
}

export type View = (el: HTMLElement, ctx: Context) => void | Promise<void>;

export function isAbort(err: unknown): boolean {
  return err instanceof DOMException && err.name === "AbortError";
}

export function loading(text: string): HTMLElement {
  return h("p", { class: "loading-note", role: "status" }, text);
}

export function problem(p: Problem, retry?: () => void, ...more: Child[]): HTMLElement {
  return h(
    "div",
    { class: "problem", role: "alert" },
    h("h2", {}, p.title),
    h("p", {}, p.detail),
    h(
      "div",
      { class: "actions" },
      retry && h("button", { type: "button", class: "button", onclick: retry }, "Try again"),
      ...more,
    ),
  );
}

/** A print image over a placeholder, with a note if it doesn't load. */
export function printImage(src: string, alt: string, eager = false): HTMLElement {
  const frame = h("div", { class: "print" });
  const img = h("img", {
    src,
    alt,
    width: 600,
    height: 750,
    loading: eager ? "eager" : "lazy",
    decoding: "async",
    onerror: () => {
      frame.classList.add("is-broken");
      frame.replaceChildren(h("span", {}, "Image didn't load"));
    },
  });
  frame.append(img);
  return frame;
}
