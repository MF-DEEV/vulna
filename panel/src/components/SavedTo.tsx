/**
 * "and are saved to vulna.toml": the file's name, with the full path on hover,
 * so a long path doesn't take over the intro.
 */
export function SavedTo(props: { path: string | null }) {
  const name = () => (props.path ?? "").split(/[\\/]/).pop() || props.path;
  return (
    <>
      {props.path ? (
        <>
          {" and are saved to "}
          <span class="mono path" title={props.path}>
            {name()}
            <span class="sr-only"> ({props.path})</span>
          </span>
        </>
      ) : (
        " and stay in memory (saving is off)"
      )}
    </>
  );
}
