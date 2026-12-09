/**
 * A file-type tile, like a document icon with a folded corner and the format
 * on a label. Decorative: the link it sits in names the file.
 */
export function FileTile(props: { kind: string }) {
  return (
    <span class="file-tile" aria-hidden="true">
      <span class="file-tile-label">{props.kind}</span>
    </span>
  );
}
