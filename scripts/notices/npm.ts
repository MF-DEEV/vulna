// Writes the panel's part of THIRD_PARTY_NOTICES.md to stdout: the npm
// packages and fonts that end up in panel/dist, and so in the binary.
import { readdirSync } from "node:fs";
import { join } from "node:path";

const panel = join(import.meta.dir, "../../panel");
const modules = join(panel, "node_modules");

/** Packages vite bundles into panel/dist. */
const BUNDLED = [
  "solid-js",
  "@tanstack/solid-virtual",
  "@tanstack/virtual-core",
  "uplot",
  "@fontsource/geist-sans",
  "@fontsource/geist-mono",
  "@fontsource/departure-mono",
];

/** Runtime dependencies that never reach the bundle, and why. */
const LEFT_OUT: Record<string, string> = {
  csstype: "type definitions only",
  seroval: "used by solid-js for server rendering only",
  "seroval-plugins": "used by solid-js for server rendering only",
};

interface Manifest {
  name: string;
  version: string;
  license?: string;
  homepage?: string;
  dependencies?: Record<string, string>;
}

async function manifest(name: string): Promise<Manifest> {
  return (await Bun.file(join(modules, name, "package.json")).json()) as Manifest;
}

// Every runtime dependency, direct or not, has to be accounted for, so a new
// one can't slip into the bundle without a notice.
const root = (await Bun.file(join(panel, "package.json")).json()) as Manifest;
const seen = new Set<string>();
const queue = Object.keys(root.dependencies ?? {});
while (queue.length > 0) {
  const name = queue.shift() ?? "";
  if (seen.has(name)) continue;
  seen.add(name);
  queue.push(...Object.keys((await manifest(name)).dependencies ?? {}));
}
const unknown = [...seen].filter((n) => !BUNDLED.includes(n) && !(n in LEFT_OUT));
const gone = BUNDLED.filter((n) => !seen.has(n));
if (gone.length > 0) {
  console.error(`no longer panel dependencies: ${gone.join(", ")}; update scripts/notices/npm.ts`);
  process.exit(1);
}
if (unknown.length > 0) {
  console.error(`panel dependencies with no notice decision: ${unknown.join(", ")}`);
  console.error("add them to BUNDLED or LEFT_OUT in scripts/notices/npm.ts");
  process.exit(1);
}

const out: string[] = [
  "## Panel",
  "",
  "The panel the binary serves is built from these npm packages and fonts.",
  "",
];
for (const name of BUNDLED) {
  const pkg = await manifest(name);
  const file = readdirSync(join(modules, name))
    .sort()
    .find((f) => /^licen[cs]e/i.test(f));
  if (file === undefined) throw new Error(`${name} has no licence file`);
  const text = (await Bun.file(join(modules, name, file)).text()).trim();
  out.push(
    `### ${pkg.name} ${pkg.version}`,
    "",
    `${pkg.license ?? "see below"}, <https://www.npmjs.com/package/${pkg.name}>`,
    "",
    "```",
    text,
    "```",
    "",
  );
}
process.stdout.write(out.join("\n"));
