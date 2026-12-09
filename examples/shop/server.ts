import { createApi } from "./api/api.ts";
import index from "./web/index.html";

function port(name: string, fallback: number): number {
  const raw = process.env[name]?.trim() || String(fallback);
  const value = Number(raw);
  if (!/^\d+$/.test(raw) || value > 65_535) {
    console.error(`${name} must be a port number from 0 to 65535, got "${raw}"`);
    process.exit(2);
  }
  return value;
}

const host = process.env["SHOP_HOST"] || "127.0.0.1";
const apiPort = port("SHOP_API_PORT", 3000);
const webPort = port("SHOP_WEB_PORT", 5173);
// Where the page sends its API calls. Unset, it uses port 8080 on the page's
// own host name, which is Vulna's proxy.
const apiUrl = process.env["SHOP_API_URL"] || null;

// Bun builds the paths of the page's bundled assets from the working directory.
process.chdir(`${import.meta.dir}/web`);

const api = createApi();

const apiServer = Bun.serve({ hostname: host, port: apiPort, fetch: api.fetch });

const webServer = Bun.serve({
  hostname: host,
  port: webPort,
  development: false,
  routes: {
    "/config.json": () => Response.json({ apiUrl }, { headers: { "cache-control": "no-store" } }),
    "/*": index,
  },
});

const proxy = apiUrl ?? "http://<the page's host>:8080, Vulna's proxy";
console.log(`shop  ${webServer.url.href}
api   ${apiServer.url.href}
The shop sends its API calls to ${proxy}.
Start Vulna in this folder with \`vulna\`, then open the panel at http://localhost:8090.`);
