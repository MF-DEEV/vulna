// Renders Markdown the way GitHub does, through GitHub's own Markdown API
// (`gh api markdown`), into a page styled after github.com's dark theme.
import { writeFile } from "node:fs/promises";

const CSS = `
  :root { color-scheme: dark; }
  body { margin: 0; background: #0d1117; color: #e6edf3;
    font: 16px/1.5 -apple-system, BlinkMacSystemFont, "Segoe UI", "Noto Sans", Helvetica, Arial, sans-serif; }
  main { max-width: 860px; margin: 0 auto; padding: 32px 32px 64px; }
  h1, h2 { border-bottom: 1px solid #3d444db3; padding-bottom: .3em; font-weight: 600; }
  h1 { font-size: 2em; } h2 { font-size: 1.5em; margin-top: 24px; } h3 { font-size: 1.25em; margin-top: 24px; }
  a { color: #4493f8; text-decoration: none; }
  code { font: 85% ui-monospace, SFMono-Regular, Menlo, monospace; background: #656c7633; padding: .2em .4em; border-radius: 6px; }
  pre { background: #151b23; padding: 16px; border-radius: 6px; overflow: auto; }
  pre code { background: none; padding: 0; font-size: 85%; }
  table { border-collapse: collapse; display: block; width: max-content; max-width: 100%; overflow: auto; margin: 0 0 16px; }
  th, td { border: 1px solid #3d444d; padding: 6px 13px; }
  th { font-weight: 600; } tr:nth-child(2n) { background: #151b23; }
  details { margin: 0 0 16px; } summary { cursor: pointer; }
  img { max-width: 100%; }
  blockquote { margin: 0; padding: 0 1em; color: #9198a1; border-left: .25em solid #3d444d; }
  .markdown-alert { padding: 8px 16px; border-left: .25em solid #4493f8; margin-bottom: 16px; }
`;

/** Turns Markdown into a standalone HTML page, as GitHub renders it. */
export async function renderMarkdown(markdown: string, out: string, base?: string): Promise<void> {
  const proc = Bun.spawn(["gh", "api", "markdown", "-f", "mode=gfm", "-F", "text=@-"], {
    stdin: new Blob([markdown]),
    stdout: "pipe",
    stderr: "pipe",
  });
  const [html, err] = await Promise.all([
    new Response(proc.stdout).text(),
    new Response(proc.stderr).text(),
  ]);
  if ((await proc.exited) !== 0) throw new Error(`gh api markdown failed: ${err}`);
  const head = base === undefined ? "" : `<base href="${base}">`;
  await writeFile(
    out,
    `<!doctype html><meta charset="utf-8">${head}<title>Rendered</title><style>${CSS}</style><main>${html}</main>\n`,
  );
}
