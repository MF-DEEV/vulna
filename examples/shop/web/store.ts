export interface CartLine {
  id: string;
  name: string;
  price: number;
  image: string;
  quantity: number;
  /** The most of this print one order can take. */
  max: number;
}

const CART = "shop.cart";
const EMAIL = "shop.email";
const API = "shop.api";
export const MAX_QUANTITY = 10;

type Area = "localStorage" | "sessionStorage";

// Reading `window.localStorage` itself throws when the browser blocks site data.
function read<T>(area: Area, key: string, fallback: T): T {
  try {
    const raw = window[area].getItem(key);
    return raw === null ? fallback : (JSON.parse(raw) as T);
  } catch {
    return fallback;
  }
}

function write(area: Area, key: string, value: unknown): void {
  try {
    window[area].setItem(key, JSON.stringify(value));
  } catch {
    // Blocked storage or a full quota: the cart then lasts as long as the page.
  }
}

function isLine(value: unknown): value is Omit<CartLine, "max"> & { max?: unknown } {
  if (typeof value !== "object" || value === null) return false;
  const l = value as Record<string, unknown>;
  return (
    typeof l["id"] === "string" &&
    typeof l["name"] === "string" &&
    typeof l["price"] === "number" &&
    Number.isFinite(l["price"]) &&
    typeof l["image"] === "string" &&
    Number.isInteger(l["quantity"]) &&
    (l["quantity"] as number) > 0
  );
}

const listeners = new Set<() => void>();
let memory: CartLine[] | null = null;

export function cart(): CartLine[] {
  if (memory === null) {
    const stored = read<unknown>("localStorage", CART, []);
    memory = (Array.isArray(stored) ? stored : []).filter(isLine).map((l) => {
      const max =
        typeof l.max === "number" && Number.isInteger(l.max)
          ? Math.min(MAX_QUANTITY, Math.max(1, l.max))
          : MAX_QUANTITY;
      return { ...l, max, quantity: Math.min(max, l.quantity) };
    });
  }
  return memory;
}

// Another tab changed the cart: read it again.
window.addEventListener("storage", (ev) => {
  if (ev.key !== CART && ev.key !== null) return;
  memory = null;
  for (const listener of listeners) listener();
});

function save(lines: CartLine[]): void {
  memory = lines;
  write("localStorage", CART, lines);
  for (const listener of listeners) listener();
}

/** Calls `listener` after every change to the cart, until the returned function is called. */
export function onCartChange(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

export function addToCart(line: Omit<CartLine, "quantity">, quantity: number): void {
  const lines = cart();
  const existing = lines.find((l) => l.id === line.id);
  const next = Math.min(line.max, (existing?.quantity ?? 0) + quantity);
  save([...lines.filter((l) => l.id !== line.id), { ...line, quantity: next }]);
}

export function setQuantity(id: string, quantity: number): void {
  save(
    cart()
      .map((l) => (l.id === id ? { ...l, quantity: Math.min(l.max, quantity) } : l))
      .filter((l) => l.quantity > 0),
  );
}

export function clearCart(): void {
  save([]);
}

export function cartCount(): number {
  return cart().reduce((n, l) => n + l.quantity, 0);
}

export function lastEmail(): string {
  const email = read<unknown>("localStorage", EMAIL, "");
  return typeof email === "string" ? email : "";
}

export function rememberEmail(email: string): void {
  write("localStorage", EMAIL, email);
}

/**
 * Where the API is: `?api=` (kept for the tab), else the server's
 * `SHOP_API_URL`, else Vulna's proxy on port 8080 of the page's host.
 */
export async function resolveApiBase(): Promise<string> {
  const fromQuery = new URLSearchParams(location.search).get("api");
  if (fromQuery !== null && /^https?:\/\//.test(fromQuery)) {
    write("sessionStorage", API, fromQuery);
  }
  const kept = read<unknown>("sessionStorage", API, null);
  if (typeof kept === "string" && kept !== "") return kept.replace(/\/$/, "");
  try {
    const res = await fetch("/config.json");
    const config = (await res.json()) as { apiUrl?: string | null };
    if (typeof config.apiUrl === "string" && config.apiUrl !== "")
      return config.apiUrl.replace(/\/$/, "");
  } catch {
    // Served without the shop's server: fall back to the proxy.
  }
  return `${location.protocol}//${location.hostname}:8080`;
}
