import { createEffect, createSignal, on, onCleanup, onMount, Show } from "solid-js";
import { loadFrame } from "../lib/video";

/**
 * A frame of the recording or a screenshot: a JPEG from Chromium or an iOS
 * Simulator, or a clip from Android that is decoded here. `lazy` waits until it scrolls into
 * view; `width` draws it no wider than that, for thumbnails.
 */
export function FrameImage(props: { src: string; alt: string; lazy?: boolean; width?: number }) {
  let canvas!: HTMLCanvasElement;
  const [state, setState] = createSignal<"waiting" | "loading" | "shown" | "failed">("waiting");
  const [inView, setInView] = createSignal(false);
  onMount(() => {
    if (!props.lazy) {
      setInView(true);
      return;
    }
    const observer = new IntersectionObserver(
      (entries) => {
        if (entries.some((e) => e.isIntersecting)) {
          setInView(true);
          observer.disconnect();
        }
      },
      { rootMargin: "200px" },
    );
    observer.observe(canvas);
    onCleanup(() => {
      observer.disconnect();
    });
  });
  createEffect(
    on([() => props.src, inView], ([src, visible]) => {
      if (!visible) return;
      const abort = new AbortController();
      onCleanup(() => {
        abort.abort();
      });
      setState("loading");
      void fetch(src, { signal: abort.signal })
        .then(async (res) => {
          if (!res.ok) throw new Error(res.statusText);
          const bitmap = await loadFrame(res, abort.signal);
          if (abort.signal.aborted) {
            bitmap.close();
            return;
          }
          const scale = props.width ? Math.min(1, props.width / bitmap.width) : 1;
          canvas.width = Math.round(bitmap.width * scale);
          canvas.height = Math.round(bitmap.height * scale);
          canvas.getContext("2d")?.drawImage(bitmap, 0, 0, canvas.width, canvas.height);
          bitmap.close();
          setState("shown");
        })
        .catch(() => {
          if (!abort.signal.aborted) setState("failed");
        });
    }),
  );
  return (
    <span class="frame-image" data-state={state()}>
      <canvas ref={canvas} role="img" aria-label={props.alt} />
      <Show when={state() === "failed"}>
        <span class="frame-gone">No longer kept</span>
      </Show>
    </span>
  );
}
