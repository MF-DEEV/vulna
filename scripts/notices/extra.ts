// Writes the notices cargo-about can't produce on its own to stdout:
// composite licence files it can't match to one licence (aws-lc), a crate
// whose only file is the licence it didn't pick (brotli-decompressor), crates
// that ship no licence file (vendored in extra/), and Rust's standard library.
import { dirname, join } from "node:path";

/** Crates whose own licence file goes in verbatim. */
const FROM_CRATE = ["aws-lc-sys", "aws-lc-rs", "brotli-decompressor"];

/** Crates that ship no licence file: the text from their repositories. */
const VENDORED: [string, string, string][] = [
  ["ts-rs and ts-rs-macros", "MIT", "ts-rs.LICENSE"],
  ["alloc-stdlib", "BSD-3-Clause", "alloc-stdlib.LICENSE"],
  ["The Rust standard library (core, alloc, std)", "MIT or Apache-2.0", "rust-std.LICENSE"],
];

interface Package {
  name: string;
  version: string;
  license: string | null;
  manifest_path: string;
}

const root = join(import.meta.dir, "../..");
const metadata = Bun.spawnSync(
  ["cargo", "metadata", "--format-version", "1", "--locked", "--offline"],
  { cwd: root, stderr: "inherit" },
);
if (metadata.exitCode !== 0) process.exit(metadata.exitCode ?? 1);
const { packages } = JSON.parse(metadata.stdout.toString()) as { packages: Package[] };

const out: string[] = [
  "## More Rust notices",
  "",
  "Licence files with the copyright lines of crates whose notices above are generic templates, and of Rust's standard library, which is linked into the binary.",
  "",
];
for (const name of FROM_CRATE) {
  const matches = packages.filter((p) => p.name === name);
  if (matches.length !== 1) throw new Error(`expected one ${name} in Cargo.lock`);
  const pkg = matches[0] as Package;
  const text = (await Bun.file(join(dirname(pkg.manifest_path), "LICENSE")).text()).trim();
  out.push(`### ${pkg.name} ${pkg.version}`, "", pkg.license ?? "", "", "```", text, "```", "");
}
for (const [what, license, file] of VENDORED) {
  const text = (await Bun.file(join(import.meta.dir, "extra", file)).text()).trim();
  out.push(`### ${what}`, "", license, "", "```", text, "```", "");
}
process.stdout.write(out.join("\n"));
