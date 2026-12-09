import { describe, expect, test } from "bun:test";

import { createApi } from "../api/api.ts";

const api = createApi();
const call = (path: string, init?: RequestInit) =>
  api.fetch(new Request(`http://shop.test${path}`, init));

const customer = {
  name: "Ada Lovelace",
  email: "ada@example.com",
  address: "1 Analytical Way",
  city: "London",
  postcode: "N1 1AA",
  country: "Ireland",
};

function order(body: unknown) {
  return call("/api/orders", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify(body),
  });
}

describe("catalogue", () => {
  test("lists every print with CORS for any page", async () => {
    const res = await call("/api/products");
    expect(res.status).toBe(200);
    expect(res.headers.get("access-control-allow-origin")).toBe("*");
    const body = (await res.json()) as { items: { id: string; image: string }[]; total: number };
    expect(body.total).toBe(12);
    expect(body.items[0]?.image).toBe("/img/tide-03-thumb.png");
  });

  test("searches names, artists and categories, and filters by category", async () => {
    const byArtist = (await (await call("/api/products?q=okafor")).json()) as { total: number };
    expect(byArtist.total).toBe(2);
    const landscapes = (await (await call("/api/products?category=Landscape&q=sun")).json()) as {
      items: { id: string }[];
    };
    expect(landscapes.items.map((p) => p.id)).toEqual(["low-sun"]);
    const none = (await (await call("/api/products?q=zzz")).json()) as { total: number };
    expect(none.total).toBe(0);
    expect((await call("/api/products?category=Nope")).status).toBe(400);
  });

  test("shows a print and its reviews, and 404s an unknown one", async () => {
    const product = (await (await call("/api/products/orbit")).json()) as Record<string, unknown>;
    expect(product["price"]).toBe(42);
    expect(product["image"]).toBe("/img/orbit.png");
    const reviews = (await (await call("/api/products/orbit/reviews")).json()) as {
      items: unknown[];
    };
    expect(reviews.items.length).toBeGreaterThanOrEqual(2);
    expect(await (await call("/api/products/orbit/reviews")).json()).toEqual(reviews);
    expect((await call("/api/products/nope")).status).toBe(404);
  });

  test("answers preflights", async () => {
    const res = await call("/api/orders", { method: "OPTIONS" });
    expect(res.status).toBe(204);
    expect(res.headers.get("access-control-allow-headers")).toBe("content-type");
  });
});

describe("images", () => {
  test("are PNGs, the thumbnail smaller, and the same each time", async () => {
    const full = new Uint8Array(await (await call("/img/orbit.png")).arrayBuffer());
    const thumb = new Uint8Array(await (await call("/img/orbit-thumb.png")).arrayBuffer());
    expect([...full.subarray(1, 4)]).toEqual([0x50, 0x4e, 0x47]);
    expect(thumb.length).toBeLessThan(full.length);
    const again = new Uint8Array(await (await call("/img/orbit.png")).arrayBuffer());
    expect(again).toEqual(full);
  });

  test("404 for anything else", async () => {
    expect((await call("/img/nope.png")).status).toBe(404);
    expect((await call("/img/orbit.jpg")).status).toBe(404);
  });
});

describe("orders", () => {
  test("places an order and finds it by id and email", async () => {
    const res = await order({
      customer,
      card: "4242 4242 4242 4242",
      items: [{ id: "orbit", quantity: 2 }],
    });
    expect(res.status).toBe(201);
    const placed = (await res.json()) as { id: string; number: string; total: number };
    expect(placed.total).toBe(84);
    expect(placed.number).toMatch(/^HT-\d+$/);
    expect(((await (await call(`/api/orders/${placed.id}`)).json()) as { id: string }).id).toBe(
      placed.id,
    );
    const mine = (await (await call("/api/orders?email=ADA@example.com")).json()) as {
      items: { id: string }[];
    };
    expect(mine.items.map((o) => o.id)).toContain(placed.id);
    expect((await call("/api/orders?email=")).status).toBe(400);
    expect((await call("/api/orders/nope")).status).toBe(404);
  });

  test("names the fields that are wrong", async () => {
    const res = await order({ customer: { ...customer, email: "nope", city: " " }, items: [] });
    expect(res.status).toBe(422);
    expect(await res.json()).toMatchObject({
      fields: { email: "Not an email address", city: "Required" },
    });
    const card = await order({ customer, card: "123", items: [{ id: "orbit", quantity: 1 }] });
    expect(await card.json()).toMatchObject({ fields: { card: "Not a card number" } });
  });

  test("declines other cards, sold-out prints and odd quantities", async () => {
    const items = [{ id: "orbit", quantity: 1 }];
    expect((await order({ customer, card: "4000000000000002", items })).status).toBe(402);
    expect(
      (await order({ customer, card: "4242424242424242", items: [{ id: "low-sun", quantity: 1 }] }))
        .status,
    ).toBe(409);
    expect(
      (await order({ customer, card: "4242424242424242", items: [{ id: "orbit", quantity: 9 }] }))
        .status,
    ).toBe(409);
    expect(
      (await order({ customer, card: "4242424242424242", items: [{ id: "orbit", quantity: 1.5 }] }))
        .status,
    ).toBe(422);
    expect((await order({ customer, card: "4242424242424242", items: [] })).status).toBe(422);
    const split = await order({
      customer,
      card: "4242424242424242",
      items: [
        { id: "orbit", quantity: 5 },
        { id: "orbit", quantity: 4 },
      ],
    });
    expect(split.status).toBe(409);
    const many = Array.from({ length: 51 }, () => ({ id: "orbit", quantity: 1 }));
    expect((await order({ customer, card: "4242424242424242", items: many })).status).toBe(422);
    const notJson = await call("/api/orders", { method: "POST", body: "{" });
    expect(notJson.status).toBe(400);
  });
});
