import { h, replace } from "./dom.ts";
import { cartCount, onCartChange, resolveApiBase } from "./store.ts";
import { cartView } from "./views/cart.ts";
import { checkoutView } from "./views/checkout.ts";
import type { View } from "./views/common.ts";
import { listView } from "./views/list.ts";
import { orderView, ordersView } from "./views/orders.ts";
import { productView } from "./views/product.ts";

const routes: [RegExp, View, string][] = [
  [/^\/$/, listView, "Prints"],
  [/^\/p\/([^/]+)$/, productView, "Print"],
  [/^\/cart$/, cartView, "Cart"],
  [/^\/checkout$/, checkoutView, "Checkout"],
  [/^\/orders$/, ordersView, "Your orders"],
  [/^\/orders\/([^/]+)$/, orderView, "Order"],
];

const notFound: View = (el) => {
  replace(
    el,
    h(
      "div",
      { class: "empty" },
      h("h1", {}, "Page not found"),
      h("p", {}, "There's nothing at this address."),
      h("a", { class: "button", href: "/" }, "See all prints"),
    ),
  );
};

const apiBase = await resolveApiBase();
const api = (path: string): string => (/^https?:\/\//.test(path) ? path : `${apiBase}${path}`);

const badge = h("span", { class: "badge" });
const drawBadge = (): void => {
  const n = cartCount();
  badge.textContent = n === 0 ? "" : String(n);
  badge.parentElement?.setAttribute("aria-label", n === 0 ? "Cart" : `Cart, ${String(n)} items`);
};

// Fragile on purpose: this banner trusts `navigator.onLine`, which only knows
// whether the device has a network, not whether the API can be reached.
const offline = h(
  "div",
  { class: "offline", role: "status", hidden: navigator.onLine },
  "You're offline. We'll keep trying in the background.",
);
const syncOffline = (): void => {
  offline.hidden = navigator.onLine;
};
window.addEventListener("online", syncOffline);
window.addEventListener("offline", syncOffline);

const main = h("main", { id: "main", tabindex: -1 });
const nav = h(
  "nav",
  { "aria-label": "Main" },
  h("a", { href: "/" }, "Prints"),
  h("a", { href: "/orders" }, "Orders"),
  h("a", { href: "/cart", class: "cart-link" }, "Cart", badge),
);

replace(
  document.body,
  h("a", { class: "skip", href: "#main" }, "Skip to content"),
  offline,
  h("header", { class: "site-header" }, h("a", { class: "brand", href: "/" }, "Halftone"), nav),
  main,
  h(
    "footer",
    { class: "site-footer" },
    h("p", {}, "Halftone is a demo shop for trying out Vulna. Nothing here is for sale."),
    h("p", { class: "mono" }, `API: ${apiBase}`),
  ),
);
onCartChange(drawBadge);
drawBadge();

let current: AbortController | null = null;

function render(focus: boolean): void {
  current?.abort();
  const controller = new AbortController();
  current = controller;
  const path = location.pathname;
  const match = routes
    .map(([pattern, view, title]) => [pattern.exec(path), view, title] as const)
    .find(([m]) => m !== null);
  const [m, view, title] = match ?? [null, notFound, "Not found"];
  document.title = `${title} · Halftone`;
  for (const link of nav.querySelectorAll("a")) {
    const href = link.getAttribute("href") ?? "";
    const here = href === "/" ? path === "/" || path.startsWith("/p/") : path.startsWith(href);
    if (here) link.setAttribute("aria-current", "page");
    else link.removeAttribute("aria-current");
  }
  replace(main);
  let params: string[] | null;
  try {
    params = (m?.slice(1) ?? []).map((p) => decodeURIComponent(p));
  } catch {
    // A malformed escape, such as /p/100%.
    params = null;
  }
  void (params === null ? notFound : view)(main, {
    params: params ?? [],
    signal: controller.signal,
    api,
    navigate,
  });
  if (focus) main.focus({ preventScroll: true });
  window.scrollTo(0, 0);
}

function navigate(path: string): void {
  history.pushState(null, "", path);
  render(true);
}

document.addEventListener("click", (ev) => {
  if (ev.defaultPrevented || ev.button !== 0 || ev.metaKey || ev.ctrlKey || ev.shiftKey) return;
  const link = (ev.target as Element).closest("a");
  if (!link || link.target !== "" || link.origin !== location.origin) return;
  if (link.getAttribute("href")?.startsWith("#")) return;
  ev.preventDefault();
  if (link.pathname + link.search !== location.pathname + location.search) {
    navigate(link.pathname + link.search);
  }
});
window.addEventListener("popstate", () => {
  render(true);
});

render(false);
