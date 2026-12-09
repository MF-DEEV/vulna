import { type Category, type Product, products, reviewsFor } from "./catalog.ts";
import { renderPrint } from "./images.ts";

export interface OrderLine {
  id: string;
  name: string;
  quantity: number;
  price: number;
}

export interface Customer {
  name: string;
  email: string;
  address: string;
  city: string;
  postcode: string;
  country: string;
}

export interface Order {
  id: string;
  number: string;
  createdAt: string;
  customer: Customer;
  items: OrderLine[];
  total: number;
  currency: "EUR";
}

const CORS = {
  "access-control-allow-origin": "*",
  "access-control-allow-methods": "GET, POST, OPTIONS",
  "access-control-allow-headers": "content-type",
  "access-control-max-age": "600",
};

const IMAGE_SIZES = { full: [600, 750], thumb: [320, 400] } as const;
const MAX_QUANTITY = 10;
const MAX_ORDERS = 500;
const MAX_LINES = 50;

function json(body: unknown, status = 200): Response {
  return Response.json(body, { status, headers: CORS });
}

function error(status: number, message: string, extra: Record<string, unknown> = {}): Response {
  return json({ error: message, ...extra }, status);
}

function summary(p: Product) {
  return {
    id: p.id,
    name: p.name,
    artist: p.artist,
    category: p.category,
    price: p.price,
    currency: p.currency,
    stock: p.stock,
    rating: p.rating,
    image: `/img/${p.id}-thumb.png`,
  };
}

function detail(p: Product) {
  return {
    ...summary(p),
    image: `/img/${p.id}.png`,
    size: p.size,
    paper: p.paper,
    description: p.description,
  };
}

const CATEGORIES = new Set<string>(["Abstract", "Landscape", "Pattern"] satisfies Category[]);
const EMAIL = /^[^\s@]+@[^\s@]+\.[^\s@]+$/;

function str(value: unknown): string {
  return typeof value === "string" ? value.trim() : "";
}

/** The checkout form's fields, or the ones that are wrong and why. */
function parseCustomer(
  raw: unknown,
): { customer: Customer } | { fields: Partial<Record<keyof Customer, string>> } {
  const input = (typeof raw === "object" && raw !== null ? raw : {}) as Record<string, unknown>;
  const customer: Customer = {
    name: str(input["name"]),
    email: str(input["email"]),
    address: str(input["address"]),
    city: str(input["city"]),
    postcode: str(input["postcode"]),
    country: str(input["country"]),
  };
  const fields: Partial<Record<keyof Customer, string>> = {};
  for (const key of Object.keys(customer) as (keyof Customer)[]) {
    if (customer[key] === "") fields[key] = "Required";
    else if (customer[key].length > 200) fields[key] = "Too long";
  }
  if (fields.email === undefined && !EMAIL.test(customer.email)) {
    fields.email = "Not an email address";
  }
  return Object.keys(fields).length === 0 ? { customer } : { fields };
}

export interface Api {
  fetch: (req: Request) => Promise<Response>;
  readonly orders: readonly Order[];
}

/** The shop's JSON API and its print images. Orders live in memory. */
export function createApi(): Api {
  const byId = new Map(products.map((p) => [p.id, p]));
  const images = new Map<string, Uint8Array<ArrayBuffer>>();
  const orders: Order[] = [];
  let nextNumber = 1042;

  function image(name: string): Response {
    const match = /^([a-z0-9-]+?)(-thumb)?\.png$/.exec(name);
    const product = match?.[1] === undefined ? undefined : byId.get(match[1]);
    if (match === null || product === undefined) return error(404, "No such image");
    let png = images.get(name);
    if (png === undefined) {
      const [width, height] = IMAGE_SIZES[match[2] === undefined ? "full" : "thumb"];
      png = renderPrint(product.style, product.palette, width, height, product.id.length * 7919);
      images.set(name, png);
    }
    return new Response(png, {
      headers: { ...CORS, "content-type": "image/png", "cache-control": "no-store" },
    });
  }

  function list(url: URL): Response {
    const q = (url.searchParams.get("q") ?? "").trim().toLowerCase();
    const category = url.searchParams.get("category") ?? "";
    if (category !== "" && !CATEGORIES.has(category)) {
      return error(400, `Unknown category ${category}`);
    }
    const items = products
      .filter((p) => category === "" || p.category === category)
      .filter(
        (p) =>
          q === "" ||
          p.name.toLowerCase().includes(q) ||
          p.artist.toLowerCase().includes(q) ||
          p.category.toLowerCase().includes(q),
      )
      .map(summary);
    return json({ items, total: items.length });
  }

  async function placeOrder(req: Request): Promise<Response> {
    let body: unknown;
    try {
      body = await req.json();
    } catch {
      return error(400, "The body isn't JSON");
    }
    const input = (typeof body === "object" && body !== null ? body : {}) as Record<
      string,
      unknown
    >;
    const parsed = parseCustomer(input["customer"]);
    if ("fields" in parsed) return error(422, "Some fields need a second look", parsed);

    const card = str(input["card"]).replaceAll(" ", "");
    if (!/^\d{16}$/.test(card)) {
      return error(422, "Some fields need a second look", {
        fields: { card: "Not a card number" },
      });
    }
    if (card !== "4242424242424242") {
      return error(402, "The card was declined. Use the test card 4242 4242 4242 4242.");
    }

    const rawItems = Array.isArray(input["items"]) ? (input["items"] as unknown[]) : [];
    if (rawItems.length === 0) return error(422, "The cart is empty");
    if (rawItems.length > MAX_LINES) return error(422, "Too many lines in one order");
    const quantities = new Map<Product, number>();
    for (const raw of rawItems) {
      const item = (typeof raw === "object" && raw !== null ? raw : {}) as Record<string, unknown>;
      const product = byId.get(str(item["id"]));
      const quantity = item["quantity"];
      if (product === undefined) return error(422, `No print with the id ${str(item["id"])}`);
      if (typeof quantity !== "number" || !Number.isInteger(quantity) || quantity < 1) {
        return error(422, `The quantity of ${product.name} must be a whole number above 0`);
      }
      quantities.set(product, (quantities.get(product) ?? 0) + quantity);
    }
    const lines: OrderLine[] = [];
    for (const [product, quantity] of quantities) {
      if (quantity > Math.min(product.stock, MAX_QUANTITY)) {
        return error(
          409,
          product.stock === 0
            ? `${product.name} is sold out`
            : `Only ${String(Math.min(product.stock, MAX_QUANTITY))} of ${product.name} can be ordered at once`,
          { id: product.id },
        );
      }
      lines.push({ id: product.id, name: product.name, quantity, price: product.price });
    }

    const order: Order = {
      id: crypto.randomUUID(),
      number: `HT-${String(nextNumber++)}`,
      createdAt: new Date().toISOString(),
      customer: parsed.customer,
      items: lines,
      total: lines.reduce((sum, l) => sum + l.price * l.quantity, 0),
      currency: "EUR",
    };
    orders.unshift(order);
    orders.length = Math.min(orders.length, MAX_ORDERS);
    return json(order, 201);
  }

  async function handle(req: Request): Promise<Response> {
    const url = new URL(req.url);
    const path = url.pathname;
    if (req.method === "OPTIONS") return new Response(null, { status: 204, headers: CORS });

    if (path.startsWith("/img/")) {
      return req.method === "GET" ? image(path.slice(5)) : error(405, "Method not allowed");
    }
    if (path === "/health") return json({ ok: true });

    const parts = path.split("/").filter(Boolean);
    if (parts[0] !== "api") return error(404, "Not found");

    if (parts[1] === "products") {
      if (req.method !== "GET") return error(405, "Method not allowed");
      if (parts.length === 2) return list(url);
      const product = byId.get(parts[2] ?? "");
      if (product === undefined) return error(404, "This print doesn't exist");
      if (parts.length === 3) return json(detail(product));
      if (parts.length === 4 && parts[3] === "reviews") {
        return json({ items: reviewsFor(product) });
      }
    }

    if (parts[1] === "orders") {
      if (parts.length === 2 && req.method === "POST") return placeOrder(req);
      if (parts.length === 2 && req.method === "GET") {
        const email = (url.searchParams.get("email") ?? "").trim().toLowerCase();
        if (email === "") return error(400, "Pass the email the orders were placed with");
        return json({ items: orders.filter((o) => o.customer.email.toLowerCase() === email) });
      }
      if (parts.length === 3 && req.method === "GET") {
        const order = orders.find((o) => o.id === parts[2]);
        return order === undefined ? error(404, "No such order") : json(order);
      }
      return error(405, "Method not allowed");
    }

    return error(404, "Not found");
  }

  return { fetch: handle, orders };
}
