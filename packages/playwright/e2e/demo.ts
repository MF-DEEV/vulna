// A tiny app to break: a page on DEMO_PAGE_PORT that lists orders from the
// API it is given, and that API on DEMO_API_PORT.
const pagePort = Number(process.env["DEMO_PAGE_PORT"] ?? 19130);
const apiPort = Number(process.env["DEMO_API_PORT"] ?? 19131);

const page = `<!doctype html>
<html lang="en">
  <meta charset="utf-8" />
  <title>Orders</title>
  <h1>Orders</h1>
  <p id="state" role="status">Loading</p>
  <button id="reload">Reload</button>
  <script>
    const api = new URLSearchParams(location.search).get("api");
    const state = document.getElementById("state");
    async function load() {
      state.textContent = "Loading";
      try {
        const res = await fetch(api + "/api/orders");
        if (!res.ok) {
          state.textContent = "Could not load orders (" + res.status + ")";
          return;
        }
        const orders = await res.json();
        state.textContent = orders.length + " orders";
      } catch {
        state.textContent = "No connection";
      }
    }
    document.getElementById("reload").addEventListener("click", load);
    load();
  </script>
</html>`;

Bun.serve({
  port: pagePort,
  hostname: "127.0.0.1",
  fetch: () => new Response(page, { headers: { "content-type": "text/html" } }),
});

Bun.serve({
  port: apiPort,
  hostname: "127.0.0.1",
  fetch: () =>
    Response.json([{ id: 1 }, { id: 2 }, { id: 3 }], {
      headers: { "access-control-allow-origin": "*" },
    }),
});

console.log(`demo page on ${String(pagePort)}, API on ${String(apiPort)}`);
