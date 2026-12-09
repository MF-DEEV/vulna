// A stand-in for a test suite, for the `vulna run` take: it buys a print
// through the proxy a few times and retries an order that fails, the way a
// careful client would. It passes as long as every order goes through in the end.
export {};

const proxy = process.env["VULNA_PROXY_URL"] ?? "";
if (proxy === "") throw new Error("run this under vulna run");

const order = {
  items: [{ id: "orbit", quantity: 1 }],
  customer: {
    name: "Ada Park",
    email: "ada@example.com",
    address: "1 Quay St",
    city: "Leeds",
    postcode: "LS1 4AP",
    country: "UK",
  },
  card: "4242 4242 4242 4242",
};

async function attempt(): Promise<string> {
  try {
    const res = await fetch(`${proxy}/api/orders`, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify(order),
      signal: AbortSignal.timeout(4000),
    });
    await res.arrayBuffer();
    return res.ok ? "ok" : String(res.status);
  } catch (e) {
    return e instanceof Error ? e.name : "error";
  }
}

let failed = 0;
for (let n = 1; n <= 6; n++) {
  const tries: string[] = [];
  for (let i = 0; i < 4; i++) {
    const got = await attempt();
    tries.push(got);
    if (got === "ok") break;
    await Bun.sleep(300);
  }
  const ok = tries.at(-1) === "ok";
  if (!ok) failed++;
  console.log(`${ok ? "✓" : "✗"} order ${String(n)}  ${tries.join(" → ")}`);
  await Bun.sleep(700);
}
console.log(failed === 0 ? "6 passed" : `${String(failed)} failed`);
process.exit(failed === 0 ? 0 : 1);
