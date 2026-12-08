//! Rebuilds the binary when the panel is rebuilt. rust-embed reads `panel/dist`
//! inside a derive macro, and Cargo does not know about that directory otherwise,
//! so a fresh `bun run build` would be ignored.

fn main() {
    println!("cargo:rerun-if-changed=../../panel/dist");
}
