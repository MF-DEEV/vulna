import { createEffect, createSignal, on, onCleanup } from "solid-js";
import { loadFrame } from "../lib/video";

/**
 * A frame of the recording or a screenshot: a JPEG from Chromium, or a clip
 * from Android that is decoded here.
 */
export function FrameImage(props: { src: string; alt: string; class?: string }) {
  let canvas!: HTMLCanvasElement;
  const [state, setState] = createSignal<"loading" | "shown" | "failed">("loading");
  createEffect(
    on(
      () => props.src,
      (src) => {
        let gone = false;
        onCleanup(() => {
          gone = true;
        });
        setState("loading");
        void fetch(src)
          .then(async (res) => {
            if (!res.ok) throw new Error(res.statusText);
            const bitmap = await loadFrame(res);
            if (gone) {
              bitmap.close();
              return;
            }
            canvas.width = bitmap.width;
            canvas.height = bitmap.height;
            canvas.getContext("2d")?.drawImage(bitmap, 0, 0);
            bitmap.close();
            setState("shown");
          })
          .catch(() => {
            if (!gone) setState("failed");
          });
      },
    ),
  );
  return (
    <canvas
      ref={canvas}
      class={props.class}
      role="img"
      aria-label={state() === "failed" ? `${props.alt} (no longer kept)` : props.alt}
      data-state={state()}
    />
  );
}
