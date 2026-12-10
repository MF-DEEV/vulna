import markUrl from "../../assets/brand/mark.svg";

/**
 * Vulna's mark, the sphere of particles with its ring, sized like a Tabler
 * icon so it can stand in for one. It is drawn in the accent colour.
 */
export function VulnaMark(props: { size?: number | string }) {
  const size = () => Number(props.size ?? 24);
  return (
    <img
      class="vulna-mark"
      src={markUrl}
      alt=""
      aria-hidden="true"
      width={Math.round(size() * 1.4)}
      height={size()}
    />
  );
}
