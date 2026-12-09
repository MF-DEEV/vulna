import { formatPrice, h, replace } from "../dom.ts";
import { describe, request } from "../http.ts";
import { type View, isAbort, printImage, problem } from "./common.ts";

const CATEGORIES = ["All", "Abstract", "Landscape", "Pattern"] as const;

interface Summary {
  id: string;
  name: unknown;
  artist: unknown;
  price: unknown;
  stock: unknown;
  image: unknown;
}

function isSummary(value: unknown): value is Summary {
  return (
    typeof value === "object" && value !== null && "id" in value && typeof value.id === "string"
  );
}

function card(p: Summary, api: (path: string) => string): HTMLElement {
  const name = typeof p.name === "string" ? p.name : "Untitled";
  const soldOut = p.stock === 0;
  return h(
    "li",
    {},
    h(
      "a",
      { class: "card", href: `/p/${encodeURIComponent(p.id)}` },
      typeof p.image === "string"
        ? printImage(api(p.image), name)
        : h("div", { class: "print is-broken" }, h("span", {}, "No image")),
      h(
        "span",
        { class: "card-text" },
        h("span", { class: "card-name" }, name),
        h("span", { class: "card-artist" }, typeof p.artist === "string" ? p.artist : ""),
        h(
          "span",
          { class: "card-price" },
          formatPrice(p.price),
          soldOut && h("span", { class: "tag" }, "Sold out"),
        ),
      ),
    ),
  );
}

export const listView: View = (el, ctx) => {
  const params = new URLSearchParams(location.search);
  let category = CATEGORIES.find((c) => c === params.get("category")) ?? "All";

  const input = h("input", {
    id: "search",
    type: "search",
    name: "q",
    autocomplete: "off",
    placeholder: "Tide, Okafor, pattern…",
    value: params.get("q") ?? "",
  });
  const chips = CATEGORIES.map((c) =>
    h(
      "button",
      {
        type: "button",
        class: "chip",
        "aria-pressed": c === category ? "true" : "false",
        onclick: () => {
          category = c;
          for (const chip of chips) {
            chip.setAttribute("aria-pressed", chip.textContent === c ? "true" : "false");
          }
          void load();
        },
      },
      c,
    ),
  );
  const results = h("div", { class: "results" });
  const busy = h("p", { class: "busy", role: "status" });

  replace(
    el,
    h(
      "header",
      { class: "page-head" },
      h("h1", {}, "Prints"),
      h("p", { class: "lede" }, "Small runs of prints from independent artists, posted in a tube."),
    ),
    h(
      "form",
      {
        class: "filters",
        role: "search",
        onsubmit: (ev: Event) => {
          ev.preventDefault();
        },
      },
      h("label", { for: "search", class: "sr-only" }, "Search prints"),
      input,
      h("div", { class: "chips", role: "group", "aria-label": "Category" }, ...chips),
    ),
    busy,
    results,
  );

  // Fragile on purpose: every keystroke sends a request and nothing cancels
  // the one before, so whichever answer arrives last wins.
  input.addEventListener("input", () => void load());

  async function load(): Promise<void> {
    const q = input.value.trim();
    const query = new URLSearchParams();
    if (q !== "") query.set("q", q);
    if (category !== "All") query.set("category", category);
    const search = query.size === 0 ? "" : `?${query.toString()}`;
    history.replaceState(null, "", `/${search}`);

    if (results.childElementCount === 0) {
      replace(
        results,
        h(
          "ul",
          { class: "grid", "aria-hidden": "true" },
          ...Array.from({ length: 8 }, () => h("li", { class: "skeleton" })),
        ),
      );
    }
    busy.textContent = "Loading prints…";

    let data: unknown;
    try {
      data = await request(ctx.api(`/api/products${search}`), {
        signal: ctx.signal,
        onRetry: (n) => {
          busy.textContent = `Still trying, attempt ${String(n + 1)} of 3…`;
        },
      });
    } catch (err) {
      if (isAbort(err)) return;
      busy.textContent = "";
      replace(
        results,
        problem(describe(err), () => void load()),
      );
      return;
    }

    busy.textContent = "";
    const raw =
      typeof data === "object" && data !== null && "items" in data && Array.isArray(data.items)
        ? (data.items as unknown[])
        : null;
    if (raw === null) {
      replace(
        results,
        problem(
          {
            title: "The shop sent something we couldn't read",
            detail: "The list of prints came back in a shape this page doesn't know.",
          },
          () => void load(),
        ),
      );
      return;
    }
    const items = raw.filter(isSummary);
    if (items.length === 0) {
      replace(
        results,
        h(
          "div",
          { class: "empty" },
          h("h2", {}, q === "" ? "Nothing here yet" : `No prints match “${q}”`),
          h(
            "p",
            {},
            q === "" ? "This category has no prints right now." : "Try another word or category.",
          ),
          q !== "" &&
            h(
              "button",
              {
                type: "button",
                class: "button ghost",
                onclick: () => {
                  input.value = "";
                  void load();
                },
              },
              "Clear search",
            ),
        ),
      );
      return;
    }
    replace(
      results,
      h(
        "p",
        { class: "count" },
        `${String(items.length)} ${items.length === 1 ? "print" : "prints"}`,
      ),
      h("ul", { class: "grid" }, ...items.map((p) => card(p, ctx.api))),
      items.length < raw.length &&
        h(
          "p",
          { class: "note" },
          `${String(raw.length - items.length)} more couldn't be shown because their data was broken.`,
        ),
    );
  }

  void load();
};
