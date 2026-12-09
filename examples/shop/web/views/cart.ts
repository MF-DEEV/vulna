import { formatPrice, h, replace } from "../dom.ts";
import { cart, onCartChange, setQuantity } from "../store.ts";
import type { View } from "./common.ts";

export function subtotal(): number {
  return cart().reduce((sum, l) => sum + l.price * l.quantity, 0);
}

export const cartView: View = (el, ctx) => {
  const draw = (): void => {
    const lines = cart();
    if (lines.length === 0) {
      replace(
        el,
        h("header", { class: "page-head" }, h("h1", {}, "Your cart")),
        h(
          "div",
          { class: "empty" },
          h("h2", {}, "Your cart is empty"),
          h("p", {}, "Prints you add show up here."),
          h("a", { class: "button", href: "/" }, "Browse prints"),
        ),
      );
      return;
    }
    replace(
      el,
      h("header", { class: "page-head" }, h("h1", {}, "Your cart")),
      h(
        "ul",
        { class: "lines" },
        ...lines.map((l) => {
          const id = `qty-${l.id}`;
          return h(
            "li",
            { class: "line" },
            h("img", { src: ctx.api(l.image), alt: "", width: 64, height: 80, loading: "lazy" }),
            h(
              "div",
              { class: "line-main" },
              h("a", { href: `/p/${encodeURIComponent(l.id)}` }, l.name),
              h("span", { class: "muted" }, formatPrice(l.price)),
            ),
            h("label", { for: id, class: "sr-only" }, `Quantity of ${l.name}`),
            h(
              "select",
              {
                id,
                onchange: (ev: Event) => {
                  setQuantity(l.id, Number((ev.currentTarget as HTMLSelectElement).value));
                },
              },
              ...Array.from({ length: l.max }, (_, i) =>
                h("option", { value: i + 1, selected: i + 1 === l.quantity }, i + 1),
              ),
            ),
            h("span", { class: "line-total" }, formatPrice(l.price * l.quantity)),
            h(
              "button",
              {
                type: "button",
                class: "link-button",
                "aria-label": `Remove ${l.name}`,
                onclick: () => {
                  setQuantity(l.id, 0);
                },
              },
              "Remove",
            ),
          );
        }),
      ),
      h(
        "div",
        { class: "summary" },
        h("p", {}, "Subtotal ", h("strong", {}, formatPrice(subtotal()))),
        h("p", { class: "muted" }, "Shipping is free inside the EU."),
        h("a", { class: "button", href: "/checkout" }, "Check out"),
      ),
    );
  };
  const stop = onCartChange(draw);
  ctx.signal.addEventListener("abort", stop, { once: true });
  draw();
};
