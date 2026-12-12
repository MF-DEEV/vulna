import pauseIcon from "@tabler/icons/filled/player-pause.svg" with { type: "text" };
import playIcon from "@tabler/icons/filled/player-play.svg" with { type: "text" };

import { tidy } from "./icons.ts";
import { pickSource } from "./sizes.ts";

// The recordings: each one shows its poster until it scrolls into view, and
// only then loads its video, at the size the screen needs (pickSource). Clips
// marked data-autoplay play while in view; the rest wait for their Play
// button. Everything waits for the button under prefers-reduced-motion, and a
// clip someone paused stays paused.

const reduced = matchMedia("(prefers-reduced-motion: reduce)");
/** How long a clip has to stay in view before it loads and plays. */
const SETTLE_MS = 280;

interface Clip {
  figure: HTMLElement;
  video: HTMLVideoElement;
  button: HTMLButtonElement;
  auto: boolean;
  /** The visitor pressed Pause, so scrolling doesn't start it again. */
  held: boolean;
  /** Most of it is on screen. */
  seen: boolean;
  /** Seen, and not set aside by the panel section's showcase (data-dormant). */
  inView: boolean;
  name: string;
}

/** What a clip shows, for its button's name: its caption, its tab, or its section. */
function nameOf(figure: HTMLElement): string {
  const caption = figure.querySelector("figcaption strong")?.textContent;
  const panel = figure.closest('[role="tabpanel"]');
  const tab = panel?.getAttribute("aria-labelledby");
  const module = tab
    ? document.getElementById(tab)?.querySelector(".module-name")?.textContent
    : null;
  const heading = figure.closest("section")?.querySelector("h2")?.textContent;
  return (caption ?? module ?? heading ?? "").replace(/\.$/, "").trim();
}

function label(clip: Clip): void {
  const playing = !clip.video.paused;
  clip.button.setAttribute(
    "aria-label",
    `${playing ? "Pause" : "Play"} the ${clip.name === "" ? "" : `${clip.name} `}recording`,
  );
  clip.figure.classList.toggle("is-playing", playing);
}

function load(clip: Clip): void {
  const poster = clip.figure.querySelector("img");
  const src = pickSource(
    clip.video.dataset["src"],
    // dataset can't name this one: "-2x" keeps its dash as a key.
    clip.video.getAttribute("data-src-2x") ?? undefined,
    clip.figure.getBoundingClientRect().width,
    window.devicePixelRatio || 1,
    Number(poster?.getAttribute("width") ?? 1200),
  );
  if (src !== undefined && clip.video.getAttribute("src") === null) {
    // A recording can skip its first seconds the first time it plays (data-start).
    const start = Number(clip.video.dataset["start"] ?? 0);
    if (start > 0) {
      clip.video.addEventListener(
        "loadedmetadata",
        () => {
          clip.video.currentTime = start;
        },
        { once: true },
      );
    }
    clip.video.src = src;
  }
}

function play(clip: Clip): void {
  load(clip);
  clip.video.play().then(
    () => {
      clip.figure.classList.add("has-played");
      label(clip);
    },
    () => {
      // Autoplay refused (a data saver, say): the button still works.
      label(clip);
    },
  );
}

function pause(clip: Clip): void {
  clip.video.pause();
  label(clip);
}

export function mountClips(root: ParentNode = document): void {
  const clips: Clip[] = [];
  for (const figure of root.querySelectorAll<HTMLElement>("[data-clip]")) {
    const video = figure.querySelector("video");
    const media = figure.querySelector(".clip-media");
    if (!video || !media) continue;
    const button = document.createElement("button");
    button.type = "button";
    button.className = "clip-toggle";
    // An icon button of a fixed size: both icons are in it and one shows.
    button.innerHTML =
      tidy(pauseIcon).replace('class="icon"', 'class="icon pause"') +
      tidy(playIcon).replace('class="icon"', 'class="icon play"');
    media.append(button);
    const clip: Clip = {
      figure,
      video,
      button,
      auto: figure.hasAttribute("data-autoplay"),
      held: false,
      seen: false,
      inView: false,
      name: nameOf(figure),
    };
    button.addEventListener("click", () => {
      if (video.paused) {
        clip.held = false;
        play(clip);
      } else {
        clip.held = true;
        pause(clip);
      }
    });
    // The label follows the video itself, so it is right while a clip loads
    // too, and when media keys start or stop it.
    for (const event of ["play", "pause"]) {
      video.addEventListener(event, () => {
        label(clip);
      });
    }
    // A recording that can't load leaves its poster, and no button to retry it.
    video.addEventListener("error", () => {
      figure.classList.remove("has-played", "is-playing");
      button.hidden = true;
    });
    label(clip);
    clips.push(clip);
  }

  const update = (clip: Clip) => {
    clip.inView = clip.seen && !clip.figure.hasAttribute("data-dormant");
    if (clip.inView && clip.auto && !clip.held && !reduced.matches) play(clip);
    else if (!clip.inView && !clip.video.paused) pause(clip);
  };

  const byFigure = new Map(clips.map((c) => [c.figure, c]));
  const settling = new Map<Clip, number>();
  // A clip loads and plays once most of it has stayed on screen for a moment,
  // so recordings that only fly past during a fast scroll never load or
  // decode; one that leaves the screen pauses at once.
  const observer = new IntersectionObserver(
    (entries) => {
      for (const entry of entries) {
        const clip = byFigure.get(entry.target as HTMLElement);
        if (!clip) continue;
        const seen = entry.intersectionRatio >= 0.4;
        clearTimeout(settling.get(clip));
        settling.delete(clip);
        if (!seen) {
          clip.seen = false;
          update(clip);
          continue;
        }
        settling.set(
          clip,
          window.setTimeout(() => {
            settling.delete(clip);
            clip.seen = true;
            update(clip);
          }, SETTLE_MS),
        );
      }
    },
    { threshold: [0, 0.4] },
  );
  for (const clip of clips) {
    observer.observe(clip.figure);
    clip.figure.addEventListener("clip:refresh", () => {
      update(clip);
    });
  }

  // A hidden tab plays nothing, and picks up where it was when it comes back.
  document.addEventListener("visibilitychange", () => {
    for (const clip of clips) {
      if (document.hidden) {
        if (!clip.video.paused) clip.video.pause();
      } else {
        update(clip);
      }
    }
  });

  reduced.addEventListener("change", () => {
    for (const clip of clips) {
      if (reduced.matches) pause(clip);
      else if (clip.inView && clip.auto && !clip.held) play(clip);
    }
  });
}
