import { formatPrice, h, replace } from "../dom.ts";
import { HttpError, TimeoutError, request } from "../http.ts";
import { cart, clearCart, lastEmail, rememberEmail } from "../store.ts";
import { subtotal } from "./cart.ts";
import type { View } from "./common.ts";

const FIELDS = [
  { name: "name", label: "Full name", autocomplete: "name", type: "text" },
  { name: "email", label: "Email", autocomplete: "email", type: "email" },
  { name: "address", label: "Street and number", autocomplete: "street-address", type: "text" },
  { name: "city", label: "City", autocomplete: "address-level2", type: "text" },
  { name: "postcode", label: "Postcode", autocomplete: "postal-code", type: "text" },
] as const;

const COUNTRIES = ["Germany", "Ireland", "Netherlands", "Poland", "Spain", "Sweden"];

type FieldName = (typeof FIELDS)[number]["name"] | "country" | "card";

function field(
  name: FieldName,
  label: string,
  control: HTMLInputElement | HTMLSelectElement,
  hint?: string,
): HTMLElement {
  control.id = `f-${name}`;
  control.name = name;
  const error = h("p", { class: "field-error", id: `f-${name}-error` });
  const hintEl = hint === undefined ? null : h("p", { class: "hint", id: `f-${name}-hint` }, hint);
  control.setAttribute(
    "aria-describedby",
    [hintEl?.id, error.id].filter((x) => x !== undefined).join(" "),
  );
  return h(
    "div",
    { class: "field" },
    h("label", { for: control.id }, label),
    control,
    hintEl,
    error,
  );
}

export const checkoutView: View = (el, ctx) => {
  if (cart().length === 0) {
    replace(
      el,
      h("header", { class: "page-head" }, h("h1", {}, "Checkout")),
      h(
        "div",
        { class: "empty" },
        h("h2", {}, "Nothing to check out"),
        h("p", {}, "Your cart is empty."),
        h("a", { class: "button", href: "/" }, "Browse prints"),
      ),
    );
    return;
  }

  const controls = new Map<FieldName, HTMLInputElement | HTMLSelectElement>();
  const inputs = FIELDS.map((f) => {
    const input = h("input", {
      type: f.type,
      autocomplete: f.autocomplete,
      required: true,
      value: f.name === "email" ? lastEmail() : "",
    });
    controls.set(f.name, input);
    return field(f.name, f.label, input);
  });
  const country = h(
    "select",
    { autocomplete: "country-name", required: true },
    ...COUNTRIES.map((c) => h("option", { value: c }, c)),
  );
  controls.set("country", country);
  const card = h("input", {
    type: "text",
    inputmode: "numeric",
    autocomplete: "cc-number",
    placeholder: "4242 4242 4242 4242",
    required: true,
  });
  controls.set("card", card);

  const status = h("div", { class: "form-status", role: "status" });
  const submit = h("button", { type: "submit", class: "button wide" }, "Place order");

  const showErrors = (errors: Partial<Record<FieldName, string>>): void => {
    for (const [name, control] of controls) {
      const message = errors[name];
      const error = el.querySelector(`#f-${name}-error`);
      if (error) error.textContent = message ?? "";
      if (message === undefined) control.removeAttribute("aria-invalid");
      else control.setAttribute("aria-invalid", "true");
    }
    const first = [...controls].find(([name]) => errors[name] !== undefined);
    first?.[1].focus();
  };

  const validate = (): Partial<Record<FieldName, string>> => {
    const errors: Partial<Record<FieldName, string>> = {};
    for (const [name, control] of controls) {
      if (control.value.trim() === "") errors[name] = "Required";
    }
    const email = controls.get("email")?.value.trim() ?? "";
    if (errors.email === undefined && !/^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(email)) {
      errors.email = "Not an email address";
    }
    if (errors.card === undefined && !/^\d{16}$/.test(card.value.replaceAll(" ", ""))) {
      errors.card = "Enter the 16 digits on the card";
    }
    return errors;
  };

  const placeOrder = async (ev: Event): Promise<void> => {
    ev.preventDefault();
    const errors = validate();
    showErrors(errors);
    if (Object.keys(errors).length > 0) {
      replace(status);
      return;
    }

    // Fragile on purpose: the button stays enabled while the order is on its
    // way, and nothing tells the server that two submissions are the same order.
    replace(status, h("p", { class: "pending" }, "Placing your order…"));
    const value = (name: FieldName): string => controls.get(name)?.value.trim() ?? "";
    let order: { id: string };
    try {
      // No abort on leaving the page: the order goes ahead either way.
      order = (await request(ctx.api("/api/orders"), {
        method: "POST",
        timeoutMs: 15_000,
        body: {
          customer: {
            name: value("name"),
            email: value("email"),
            address: value("address"),
            city: value("city"),
            postcode: value("postcode"),
            country: value("country"),
          },
          card: value("card"),
          items: cart().map((l) => ({ id: l.id, quantity: l.quantity })),
        },
      })) as { id: string };
    } catch (err) {
      if (ctx.signal.aborted) return;
      const body = err instanceof HttpError ? (err.body as Record<string, unknown> | null) : null;
      if (err instanceof HttpError && err.status === 422 && typeof body?.["fields"] === "object") {
        showErrors(body["fields"] as Partial<Record<FieldName, string>>);
        replace(
          status,
          h("p", { class: "error", role: "alert" }, "Some fields need a second look."),
        );
      } else if (
        err instanceof HttpError &&
        err.status < 500 &&
        typeof body?.["error"] === "string"
      ) {
        replace(status, h("p", { class: "error", role: "alert" }, body["error"]));
      } else if (err instanceof TimeoutError) {
        replace(
          status,
          h(
            "p",
            { class: "error", role: "alert" },
            "We didn't hear back in time. Your order may have gone through, so check ",
            h("a", { href: "/orders" }, "your orders"),
            " before you try again.",
          ),
        );
      } else {
        // Fragile on purpose: the order may well exist (the answer could have
        // been lost on the way back), but this says it doesn't.
        replace(
          status,
          h(
            "p",
            { class: "error", role: "alert" },
            "We couldn't place your order. You haven't been charged, so try again.",
          ),
        );
      }
      return;
    }
    rememberEmail(value("email"));
    clearCart();
    if (!ctx.signal.aborted) ctx.navigate(`/orders/${encodeURIComponent(order.id)}`);
  };

  replace(
    el,
    h("header", { class: "page-head" }, h("h1", {}, "Checkout")),
    h(
      "div",
      { class: "checkout" },
      h(
        "form",
        { class: "checkout-form", novalidate: true, onsubmit: (ev: Event) => void placeOrder(ev) },
        h("fieldset", {}, h("legend", {}, "Contact"), ...inputs.slice(0, 2)),
        h(
          "fieldset",
          {},
          h("legend", {}, "Shipping"),
          ...inputs.slice(2),
          field("country", "Country", country),
        ),
        h(
          "fieldset",
          {},
          h("legend", {}, "Payment"),
          field(
            "card",
            "Card number",
            card,
            "This is a demo. Use the test card 4242 4242 4242 4242.",
          ),
        ),
        submit,
        status,
      ),
      h(
        "aside",
        { class: "summary", "aria-label": "Order summary" },
        h("h2", {}, "Order summary"),
        h(
          "ul",
          { class: "summary-lines" },
          ...cart().map((l) =>
            h(
              "li",
              {},
              h("span", {}, `${String(l.quantity)} × ${l.name}`),
              h("span", {}, formatPrice(l.price * l.quantity)),
            ),
          ),
        ),
        h("p", { class: "summary-total" }, "Total ", h("strong", {}, formatPrice(subtotal()))),
      ),
    ),
  );
};
