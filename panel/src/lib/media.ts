import { createSignal, onCleanup, type Accessor } from "solid-js";

/** Whether a media query matches, kept up to date while the owner lives. */
export function createMedia(query: string): Accessor<boolean> {
  const media = window.matchMedia(query);
  const [matches, setMatches] = createSignal(media.matches);
  const update = () => setMatches(media.matches);
  media.addEventListener("change", update);
  onCleanup(() => {
    media.removeEventListener("change", update);
  });
  return matches;
}
