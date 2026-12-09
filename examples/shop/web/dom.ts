export type Child = Node | string | number | null | undefined | false;

type Props = Record<string, string | number | boolean | EventListener | null | undefined>;

/** Creates an element: `on*` props become listeners, the rest attributes. */
export function h<K extends keyof HTMLElementTagNameMap>(
  tag: K,
  props: Props = {},
  ...children: Child[]
): HTMLElementTagNameMap[K] {
  const el = document.createElement(tag);
  for (const [key, value] of Object.entries(props)) {
    if (value === null || value === undefined || value === false) continue;
    if (typeof value === "function") {
      el.addEventListener(key.slice(2).toLowerCase(), value);
    } else {
      el.setAttribute(key, value === true ? "" : String(value));
    }
  }
  append(el, children);
  return el;
}

export function append(el: Element, children: Child[]): void {
  for (const child of children) {
    if (child === null || child === undefined || child === false) continue;
    el.append(child instanceof Node ? child : String(child));
  }
}

export function replace(el: Element, ...children: Child[]): void {
  el.replaceChildren();
  append(el, children);
}

const euro = new Intl.NumberFormat("en-IE", { style: "currency", currency: "EUR" });

/** A price for display; anything that isn't a number shows as unknown. */
export function formatPrice(value: unknown): string {
  return typeof value === "number" && Number.isFinite(value) ? euro.format(value) : "Price unknown";
}
