// Icons come from Tabler, the set the panel uses, inlined as SVG so they take
// the text colour and need no requests. The page names them as @ICON(name)@
// (filled ones as @ICON(filled/name)@), filled in at build time; scripts import
// the SVG files as text and pass them through tidy() too. Brand marks Tabler
// draws only as outlines, such as the Apple logo and Tux, come from Simple
// Icons as @ICON(si/slug)@.

/** Where an icon's SVG file is, under node_modules. */
export function iconPath(name: string): string {
  const [set, file] = name.includes("/") ? name.split("/") : ["outline", name];
  if (set === "si") return `simple-icons/icons/${file ?? ""}.svg`;
  return `@tabler/icons/icons/${set ?? "outline"}/${file ?? ""}.svg`;
}

/** An icon's SVG as the page wants it: no size, class or title of its own, in the text colour, hidden from assistive technology. */
export function tidy(svg: string): string {
  const clean = svg
    .replace(/<path stroke="none" d="M0 0h24v24H0z" fill="none"\s*\/>/, "")
    .replace(/<title>[^<]*<\/title>/, "")
    .replace(/\s(?:width|height|class|role)="[^"]*"/g, "");
  const filled = /<svg[^>]*\sfill=/.test(clean) ? "" : ' fill="currentColor"';
  return clean
    .replace("<svg", `<svg class="icon" aria-hidden="true" focusable="false"${filled}`)
    .replace(/\s+/g, " ")
    .replace(/>\s+</g, "><")
    .replace(/\s+(\/?)>/g, "$1>")
    .trim();
}

/** The names of the icons a page asks for, once each. */
export function iconsNamedIn(html: string): string[] {
  return [...new Set([...html.matchAll(/@ICON\(([a-z0-9/-]+)\)@/g)].map((m) => m[1] ?? ""))];
}

/** The page with each @ICON(name)@ swapped for its SVG. */
export function fillIcons(html: string, icons: ReadonlyMap<string, string>): string {
  return html.replace(/@ICON\(([a-z0-9/-]+)\)@/g, (_, name: string) => {
    const svg = icons.get(name);
    if (svg === undefined) throw new Error(`no icon named ${name}`);
    return svg;
  });
}
