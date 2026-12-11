// SVG files imported `with { type: "text" }` arrive as their source.
declare module "*.svg" {
  const source: string;
  export default source;
}
