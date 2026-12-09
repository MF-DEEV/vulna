/** Screen sizes the Device view frames the app at. */
export type Preset = "phone" | "tablet" | "laptop" | "fill";

export interface Size {
  width: number;
  height: number;
}

export interface PresetInfo {
  id: Preset;
  label: string;
  /** CSS pixels in portrait; `null` fills the stage. */
  size: Size | null;
  /** Width of the frame drawn around the screen, in CSS pixels. */
  bezel: number;
}

export const PRESETS: readonly PresetInfo[] = [
  { id: "phone", label: "Phone", size: { width: 390, height: 844 }, bezel: 10 },
  { id: "tablet", label: "Tablet", size: { width: 820, height: 1180 }, bezel: 12 },
  { id: "laptop", label: "Laptop", size: { width: 1280, height: 800 }, bezel: 6 },
  { id: "fill", label: "Fill", size: null, bezel: 0 },
];

export function presetInfo(id: Preset): PresetInfo {
  return PRESETS.find((p) => p.id === id) ?? (PRESETS[0] as PresetInfo);
}

/** The screen size for a preset, turned sideways when `rotated`. */
export function screenSize(id: Preset, rotated: boolean): Size | null {
  const size = presetInfo(id).size;
  if (!size) return null;
  return rotated ? { width: size.height, height: size.width } : size;
}

/** A device's corner radius at full size, in CSS pixels. */
const CORNER: Record<Preset, number> = { phone: 46, tablet: 28, laptop: 10, fill: 0 };

/**
 * The corner radius of a device drawn at `scale`: it shrinks with the screen,
 * so a small phone doesn't clip its page's corners, down to 12 px.
 */
export function cornerRadius(preset: Preset, scale: number): number {
  const full = CORNER[preset];
  return Math.round(Math.min(full, Math.max(full * scale, 12)));
}

/** How much a screen has to shrink to fit `box`; never more than 1. */
export function fitScale(screen: Size, box: Size): number {
  if (screen.width <= 0 || screen.height <= 0) return 1;
  const scale = Math.min(1, box.width / screen.width, box.height / screen.height);
  return Math.max(0.1, scale);
}

const isLoopback = (host: string) =>
  host === "localhost" ||
  host.endsWith(".localhost") ||
  host === "[::1]" ||
  /^127\.\d{1,3}\.\d{1,3}\.\d{1,3}$/.test(host);

/** IPv4 or IPv6 literal, or a name that may resolve to either. */
const family = (host: string): "v4" | "v6" | "name" =>
  host.startsWith("[") ? "v6" : /^\d{1,3}(\.\d{1,3}){3}$/.test(host) ? "v4" : "name";

/**
 * Where the panel frames the frontend. On the panel's own host when that
 * reaches it, so the app and the panel are the same site and the app's
 * cookies, SameSite ones included, work as they do outside the frame.
 */
export function frameOrigin(frontendUrl: string, page: { hostname: string }): string | null {
  let url: URL;
  try {
    url = new URL(frontendUrl);
  } catch {
    return null;
  }
  const own = url.hostname;
  const here = page.hostname;
  let host = own;
  if (own === "0.0.0.0") {
    // Listening on every IPv4 address.
    host = family(here) === "v6" ? "127.0.0.1" : here;
  } else if (own === "[::]") {
    host = here;
  } else if (isLoopback(own) && isLoopback(here)) {
    // `localhost` reaches either family; a literal only its own.
    if (family(here) === "name" || family(here) === family(own)) host = here;
  }
  return `${url.protocol}//${host}${url.port ? `:${url.port}` : ""}`;
}

/**
 * Whether the frontend can't be reached from the device the panel is open
 * on: it listens on loopback only (or on IPv4 only, for a panel opened over
 * IPv6) and the panel was opened from elsewhere.
 */
export function frameOutOfReach(frontendUrl: string, page: { hostname: string }): boolean {
  let own: string;
  try {
    own = new URL(frontendUrl).hostname;
  } catch {
    return false;
  }
  const here = page.hostname;
  if (isLoopback(own)) return !isLoopback(here);
  // Every IPv4 address, while the panel was opened over IPv6 from elsewhere.
  return own === "0.0.0.0" && family(here) === "v6" && !isLoopback(here);
}

/** What the address bar shows for `href`: its path when it is on the frontend. */
export function addressOf(href: string, origin: string): string {
  try {
    const url = new URL(href);
    return url.origin === new URL(origin).origin ? url.pathname + url.search + url.hash : href;
  } catch {
    return href;
  }
}

/**
 * Where the address bar takes the frame. Whatever is typed is a path on the
 * frontend; a full URL keeps only its path, query and fragment, so pasting
 * the dev server's own address works too.
 */
export function resolveAddress(input: string, origin: string): string {
  // URL parsing drops tabs and line breaks, which could join `/` and `/host`.
  const text = input.replace(/[\t\n\r]/g, "").trim();
  let path = text;
  if (/^[a-z][a-z\d+.-]*:\/\//i.test(text)) {
    try {
      const url = new URL(text);
      path = url.pathname + url.search + url.hash;
    } catch {
      // Not a URL after all; take it as a path.
    }
  }
  // A leading `//` would make it another host.
  return new URL(`/${path.replace(/^[/\\]+/, "")}`, `${origin}/`).href;
}

/**
 * The address a framed page reports through Vulna's frame script, when it is
 * a page on the frontend at `origin`.
 */
export function frameMessage(data: unknown, origin: string): string | null {
  if (typeof data !== "object" || data === null) return null;
  const { type, href } = data as { type?: unknown; href?: unknown };
  if (type !== "vulna:frame" || typeof href !== "string") return null;
  try {
    return new URL(href).origin === new URL(origin).origin ? href : null;
  } catch {
    return null;
  }
}

const STORAGE_KEY = "vulna.device";

/** What shows the app: a frame in the panel, Vulna's own Chromium, Android or iOS. */
export type Source = "frame" | "chromium" | "android" | "ios";

export interface DevicePrefs {
  preset: Preset;
  rotated: boolean;
  source: Source;
}

/** The last screen size picked in this browser. */
export function loadPrefs(): DevicePrefs {
  const fallback: DevicePrefs = { preset: "phone", rotated: false, source: "frame" };
  try {
    const raw = localStorage.getItem(STORAGE_KEY);
    if (!raw) return fallback;
    const parsed = JSON.parse(raw) as Partial<DevicePrefs>;
    const preset = PRESETS.find((p) => p.id === parsed.preset)?.id ?? fallback.preset;
    const source =
      parsed.source === "chromium" || parsed.source === "android" || parsed.source === "ios"
        ? parsed.source
        : "frame";
    return { preset, rotated: parsed.rotated === true, source };
  } catch {
    return fallback;
  }
}

export function savePrefs(prefs: DevicePrefs): void {
  try {
    localStorage.setItem(STORAGE_KEY, JSON.stringify(prefs));
  } catch {
    // Private windows and blocked storage just forget the choice.
  }
}
