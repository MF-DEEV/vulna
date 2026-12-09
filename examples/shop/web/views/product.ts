import { h, replace } from "../dom.ts";
import { HttpError, describe, request } from "../http.ts";
import { MAX_QUANTITY, addToCart } from "../store.ts";
import { type View, isAbort, loading, printImage, problem } from "./common.ts";

interface Product {
  id: string;
  name: string;
  artist: string;
  category: string;
  price: number;
  stock: number;
  size: string;
  paper: string;
  description: string;
  image: string;
}

interface Review {
  id: string;
  author: string;
  rating: number;
  body: string;
  date: string;
}

function stars(rating: number): string {
  return `${"★".repeat(rating)}${"☆".repeat(5 - rating)}`;
}

function loadReviews(el: HTMLElement, url: string): void {
  replace(el, loading("Loading reviews…"));
  // Fragile on purpose: no time limit and no retry, so a request that never
  // gets an answer leaves the reviews loading forever.
  fetch(url)
    .then(async (res) => {
      if (!res.ok) throw new HttpError(res.status, null);
      return (await res.json()) as { items: Review[] };
    })
    .then(({ items }) => {
      if (items.length === 0) {
        replace(el, h("p", { class: "muted" }, "No reviews yet."));
        return;
      }
      replace(
        el,
        h(
          "ul",
          { class: "reviews" },
          ...items.map((r) =>
            h(
              "li",
              {},
              h(
                "p",
                { class: "review-head" },
                h("span", { "aria-label": `${String(r.rating)} out of 5` }, stars(r.rating)),
                ` ${r.author}, ${r.date}`,
              ),
              h("p", {}, r.body),
            ),
          ),
        ),
      );
    })
    .catch(() => {
      replace(
        el,
        h(
          "div",
          { class: "inline-problem", role: "alert" },
          h("p", {}, "Couldn't load the reviews."),
          h(
            "button",
            {
              type: "button",
              class: "button ghost",
              onclick: () => {
                loadReviews(el, url);
              },
            },
            "Try again",
          ),
        ),
      );
    });
}

function stockLine(stock: number): string {
  if (stock === 0) return "Sold out";
  if (stock <= 5) return `Only ${String(stock)} left`;
  return "In stock";
}

function render(el: HTMLElement, product: Product, api: (path: string) => string): void {
  // Fragile on purpose: unlike the list, this trusts `price` to be a number.
  const price = `€${product.price.toFixed(2)}`;

  const quantity = h(
    "select",
    { id: "quantity", name: "quantity" },
    ...Array.from({ length: Math.min(product.stock, MAX_QUANTITY) }, (_, i) =>
      h("option", { value: i + 1 }, i + 1),
    ),
  );
  const added = h("p", { class: "added", role: "status" });
  const buy =
    product.stock > 0
      ? h(
          "form",
          {
            class: "buy",
            onsubmit: (ev: Event) => {
              ev.preventDefault();
              addToCart(
                {
                  id: product.id,
                  name: product.name,
                  price: product.price,
                  image: product.image,
                  max: Math.min(product.stock, MAX_QUANTITY),
                },
                Number(quantity.value),
              );
              replace(added, "Added to your cart. ", h("a", { href: "/cart" }, "Go to cart"));
            },
          },
          h("label", { for: "quantity" }, "Quantity"),
          quantity,
          h("button", { type: "submit", class: "button" }, "Add to cart"),
        )
      : h("p", { class: "tag big" }, "Sold out");

  const reviews = h("div", { class: "reviews-body" });
  replace(
    el,
    h("a", { class: "back", href: "/" }, "← All prints"),
    h(
      "article",
      { class: "product" },
      printImage(api(product.image), product.name, true),
      h(
        "div",
        { class: "product-info" },
        h("p", { class: "eyebrow" }, product.category),
        h("h1", {}, product.name),
        h("p", { class: "artist" }, `by ${product.artist}`),
        h("p", { class: "price" }, price),
        h("p", { class: "stock" }, stockLine(product.stock)),
        buy,
        added,
        h(
          "dl",
          { class: "specs" },
          h("dt", {}, "Size"),
          h("dd", {}, product.size),
          h("dt", {}, "Paper"),
          h("dd", {}, product.paper),
        ),
        h("p", { class: "description" }, product.description),
      ),
    ),
    h(
      "section",
      { class: "reviews-section", "aria-labelledby": "reviews-title" },
      h("h2", { id: "reviews-title" }, "Reviews"),
      reviews,
    ),
  );
  loadReviews(reviews, api(`/api/products/${encodeURIComponent(product.id)}/reviews`));
}

export const productView: View = async (el, ctx) => {
  const id = ctx.params[0] ?? "";
  const load = async (): Promise<void> => {
    replace(
      el,
      h("a", { class: "back", href: "/" }, "← All prints"),
      h(
        "div",
        { class: "product" },
        h("div", { class: "print skeleton", "aria-hidden": "true" }),
        loading("Loading print…"),
      ),
    );
    const note = el.querySelector(".loading-note");
    let product: Product;
    try {
      product = (await request(ctx.api(`/api/products/${encodeURIComponent(id)}`), {
        signal: ctx.signal,
        onRetry: (n) => {
          if (note) note.textContent = `Still trying, attempt ${String(n + 1)} of 3…`;
        },
      })) as Product;
    } catch (err) {
      if (isAbort(err)) return;
      if (err instanceof HttpError && err.status === 404) {
        replace(
          el,
          problem(
            { title: "This print doesn't exist", detail: "It may have been taken down." },
            undefined,
            h("a", { class: "button ghost", href: "/" }, "See all prints"),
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
    render(el, product, ctx.api);
  };
  await load();
};
