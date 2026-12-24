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
  "motion",
  "framer-motion",
  "motion-dom",
  "motion-utils",
  "ogl",
  "@tabler/icons-solidjs",
  "uqr",
  "@fontsource/geist-sans",
  "@fontsource/geist-mono",
];

/** Runtime dependencies that never reach the bundle, and why. */
const LEFT_OUT: Record<string, string> = {
  csstype: "type definitions only",
  seroval: "used by solid-js for server rendering only",
  "seroval-plugins": "used by solid-js for server rendering only",
  tslib: "declared by motion and framer-motion, whose ES builds use none of its helpers",
  "@tabler/icons": "the SVG sources; @tabler/icons-solidjs carries its own copy of each icon",
};

/**
 * Build tools that put code of their own into the bundle, with the part of
 * their licence file that covers it. Vite adds a helper that loads the WebGL
 * chunks the Monitor imports on demand.
 */
const INJECTED: Record<string, { from: string; to: string }> = {
  vite: { from: "# Vite core license", to: "# Licenses of bundled dependencies" },
};

/**
 * Packages that ship no licence file but print their licence in the README,
 * from this heading to the end.
 */
const LICENCE_IN_README: Record<string, string> = {
  ogl: "## Unlicense",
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
  "The panel the binary serves is built from these npm packages and fonts. The demo app (`vulna --demo`) uses the same Geist fonts.",
  "",
];
for (const name of BUNDLED) {
  const pkg = await manifest(name);
  const file = readdirSync(join(modules, name))
    .sort()
    .find((f) => /^licen[cs]e/i.test(f));
  const heading = LICENCE_IN_README[name];
  let text: string;
  if (file !== undefined) {
    text = (await Bun.file(join(modules, name, file)).text()).trim();
  } else if (heading !== undefined) {
    const readme = await Bun.file(join(modules, name, "README.md")).text();
    const at = readme.indexOf(heading);
    if (at === -1) throw new Error(`${name}'s README has no "${heading}" section`);
    text = readme.slice(at + heading.length).trim();
  } else {
    throw new Error(`${name} has no licence file`);
  }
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
for (const [name, part] of Object.entries(INJECTED)) {
  const pkg = await manifest(name);
  const file = readdirSync(join(modules, name))
    .sort()
    .find((f) => /^licen[cs]e/i.test(f));
  if (file === undefined) throw new Error(`${name} has no licence file`);
  const full = await Bun.file(join(modules, name, file)).text();
  const start = full.indexOf(part.from);
  const end = full.indexOf(part.to, start);
  if (start === -1 || end === -1) throw new Error(`${name}'s licence file has changed its layout`);
  out.push(
    `### ${pkg.name} ${pkg.version}`,
    "",
    `${pkg.license ?? "see below"}, <https://www.npmjs.com/package/${pkg.name}>, for the code it adds to the bundle`,
    "",
    "```",
    full.slice(start + part.from.length, end).trim(),
    "```",
    "",
  );
}
process.stdout.write(out.join("\n"));
