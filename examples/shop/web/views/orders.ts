import { formatPrice, h, replace } from "../dom.ts";
import { HttpError, describe, request } from "../http.ts";
import { lastEmail, rememberEmail } from "../store.ts";
import { type View, isAbort, loading, problem } from "./common.ts";

interface Order {
  id: string;
  number: string;
  createdAt: string;
  customer: { name: string; email: string };
  items: { id: string; name: string; quantity: number; price: number }[];
  total: number;
}

function isOrder(value: unknown): value is Order {
  if (typeof value !== "object" || value === null) return false;
  const o = value as Record<string, unknown>;
  const customer = o["customer"] as Record<string, unknown> | null | undefined;
  return (
    typeof o["id"] === "string" &&
    typeof o["number"] === "string" &&
    typeof o["createdAt"] === "string" &&
    typeof customer?.["name"] === "string" &&
    typeof customer["email"] === "string" &&
    Array.isArray(o["items"]) &&
    o["items"].every(
      (l: unknown) =>
        typeof l === "object" &&
        l !== null &&
        typeof (l as Record<string, unknown>)["name"] === "string",
    )
  );
}

const unreadable = {
  title: "The shop sent something we couldn't read",
  detail: "The answer came back in a shape this page doesn't know.",
};

const date = new Intl.DateTimeFormat("en-GB", { dateStyle: "medium", timeStyle: "short" });

function lines(order: Order): HTMLElement {
  return h(
    "ul",
    { class: "summary-lines" },
    ...order.items.map((l) =>
      h(
        "li",
        {},
        h("span", {}, `${String(l.quantity)} × ${l.name}`),
        h("span", {}, formatPrice(l.price * l.quantity)),
      ),
    ),
  );
}

export const orderView: View = async (el, ctx) => {
  const id = ctx.params[0] ?? "";
  const load = async (): Promise<void> => {
    replace(el, loading("Loading your order…"));
    let order: unknown;
    try {
      order = await request(ctx.api(`/api/orders/${encodeURIComponent(id)}`), {
        signal: ctx.signal,
      });
    } catch (err) {
      if (isAbort(err)) return;
      if (err instanceof HttpError && err.status === 404) {
        replace(
          el,
          problem(
            {
              title: "We can't find this order",
              detail: "The shop keeps orders only while its server runs.",
            },
            undefined,
            h("a", { class: "button ghost", href: "/orders" }, "Your orders"),
          ),
        );
        return;
      }
      replace(
        el,
        problem(describe(err), () => void load()),
      );
      return;
    }
    if (!isOrder(order)) {
      replace(
        el,
        problem(unreadable, () => void load()),
      );
      return;
    }
    replace(
      el,
      h(
        "div",
        { class: "confirmation" },
        h("p", { class: "eyebrow" }, `Order ${order.number}`),
        h("h1", {}, `Thank you, ${order.customer.name}`),
        h(
          "p",
          { class: "lede" },
          `Your order is confirmed. We'll email ${order.customer.email} when it ships.`,
        ),
        lines(order),
        h("p", { class: "summary-total" }, "Total ", h("strong", {}, formatPrice(order.total))),
        h(
          "div",
          { class: "actions" },
          h("a", { class: "button", href: "/" }, "Keep browsing"),
          h("a", { class: "button ghost", href: "/orders" }, "Your orders"),
        ),
      ),
    );
  };
  await load();
};

export const ordersView: View = (el, ctx) => {
  const input = h("input", {
    id: "orders-email",
    type: "email",
    autocomplete: "email",
    required: true,
    value: lastEmail(),
  });
  const results = h("div", { class: "results" });

  const load = async (): Promise<void> => {
    const email = input.value.trim();
    if (email === "") {
      replace(results, h("p", { class: "muted" }, "Orders you place show up here."));
      return;
    }
    rememberEmail(email);
    replace(results, loading("Loading your orders…"));
    let data: unknown;
    try {
      data = await request(ctx.api(`/api/orders?email=${encodeURIComponent(email)}`), {
        signal: ctx.signal,
      });
    } catch (err) {
      if (isAbort(err)) return;
      replace(
        results,
        problem(describe(err), () => void load()),
      );
      return;
    }
    const items =
      typeof data === "object" && data !== null && "items" in data && Array.isArray(data.items)
        ? (data.items as unknown[])
        : null;
    if (items === null) {
      replace(
        results,
        problem(unreadable, () => void load()),
      );
      return;
    }
    const orders = items.filter(isOrder);
    if (orders.length === 0) {
      replace(
        results,
        h(
          "div",
          { class: "empty" },
          h("h2", {}, "No orders yet"),
          h("p", {}, `Nothing was ordered with ${email} since the shop started.`),
        ),
      );
      return;
    }
    replace(
      results,
      h(
        "ul",
        { class: "orders" },
        ...orders.map((o) =>
          h(
            "li",
            { class: "order" },
            h(
              "a",
              { href: `/orders/${encodeURIComponent(o.id)}` },
              h("strong", {}, o.number),
              h("span", { class: "muted" }, date.format(new Date(o.createdAt))),
              h("span", {}, formatPrice(o.total)),
            ),
            lines(o),
          ),
        ),
      ),
    );
  };

  replace(
    el,
    h("header", { class: "page-head" }, h("h1", {}, "Your orders")),
    h(
      "form",
      {
        class: "lookup",
        onsubmit: (ev: Event) => {
          ev.preventDefault();
          void load();
        },
      },
      h("label", { for: "orders-email" }, "Email you ordered with"),
      input,
      h("button", { type: "submit", class: "button ghost" }, "Show orders"),
    ),
    results,
  );
  void load();
};
