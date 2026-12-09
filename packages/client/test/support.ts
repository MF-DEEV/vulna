import { join } from "node:path";

/** The `vulna` binary under test: `VULNA_BIN`, else the workspace's debug build. */
export const binary =
  process.env["VULNA_BIN"] ?? join(import.meta.dir, "../../../target/debug/vulna");

/** An API that answers `{"path": ...}` to everything, with CORS for any page. */
export function upstream(): { url: string; stop: () => Promise<void> } {
  const server = Bun.serve({
    port: 0,
    hostname: "127.0.0.1",
    fetch(req) {
      return Response.json(
        { path: new URL(req.url).pathname },
        { headers: { "access-control-allow-origin": "*" } },
      );
    },
  });
  return { url: `http://127.0.0.1:${String(server.port)}`, stop: () => server.stop(true) };
}
