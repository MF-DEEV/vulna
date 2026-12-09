/** The API answered with a status outside 2xx. */
export class HttpError extends Error {
  readonly status: number;
  readonly body: unknown;

  constructor(status: number, body: unknown) {
    super(`HTTP ${String(status)}`);
    this.name = "HttpError";
    this.status = status;
    this.body = body;
  }
}

/** The request never got an answer: refused, reset or cut off before the headers. */
export class NetworkError extends Error {
  constructor(cause: unknown) {
    super("Network error", { cause });
    this.name = "NetworkError";
  }
}

/** No answer within the time limit. */
export class TimeoutError extends Error {
  readonly ms: number;

  constructor(ms: number) {
    super(`No answer within ${String(ms)} ms`);
    this.name = "TimeoutError";
    this.ms = ms;
  }
}

/** An answer came, but its body broke off or isn't JSON. */
export class BadResponseError extends Error {
  constructor(cause: unknown) {
    super("The response couldn't be read", { cause });
    this.name = "BadResponseError";
  }
}

export interface RequestOptions {
  method?: "GET" | "POST";
  body?: unknown;
  /** Per attempt. 5 s by default. */
  timeoutMs?: number;
  /** Extra attempts after a failure worth retrying. 2 for GET and 0 for POST by default. */
  retries?: number;
  signal?: AbortSignal;
  /** Called before each retry, with its number from 1. */
  onRetry?: (attempt: number) => void;
}

const RETRY_STATUS = new Set([429, 502, 503, 504]);
export const DEFAULT_TIMEOUT_MS = 5000;

export function retryable(err: unknown): boolean {
  return (
    err instanceof NetworkError ||
    err instanceof BadResponseError ||
    (err instanceof HttpError && RETRY_STATUS.has(err.status))
  );
}

/** 400 ms, then 1.2 s, then 3.6 s. */
export function backoffMs(attempt: number): number {
  return 400 * 3 ** attempt;
}

function sleep(ms: number, signal: AbortSignal | undefined): Promise<void> {
  return new Promise((resolve, reject) => {
    const timer = setTimeout(resolve, ms);
    signal?.addEventListener(
      "abort",
      () => {
        clearTimeout(timer);
        reject(signal.reason as Error);
      },
      { once: true },
    );
  });
}

async function once(url: string, options: RequestOptions): Promise<unknown> {
  const ms = options.timeoutMs ?? DEFAULT_TIMEOUT_MS;
  const timeout = AbortSignal.timeout(ms);
  const signal = options.signal ? AbortSignal.any([options.signal, timeout]) : timeout;
  const failed = (err: unknown, wrap: (err: unknown) => Error): Error => {
    if (options.signal?.aborted) return options.signal.reason as Error;
    if (timeout.aborted) return new TimeoutError(ms);
    return wrap(err);
  };

  let res: Response;
  try {
    res = await fetch(url, {
      method: options.method ?? "GET",
      headers: options.body === undefined ? {} : { "content-type": "application/json" },
      body: options.body === undefined ? null : JSON.stringify(options.body),
      signal,
    });
  } catch (err) {
    throw failed(err, (e) => new NetworkError(e));
  }

  let text: string;
  try {
    text = await res.text();
  } catch (err) {
    throw failed(err, (e) => new BadResponseError(e));
  }
  let body: unknown = null;
  if (text !== "") {
    try {
      body = JSON.parse(text);
    } catch (err) {
      if (res.ok) throw new BadResponseError(err);
    }
  }
  if (!res.ok) throw new HttpError(res.status, body);
  return body;
}

/** Fetches JSON, with a time limit per attempt and retries for GETs that may work next time. */
export async function request(url: string, options: RequestOptions = {}): Promise<unknown> {
  const retries = options.retries ?? ((options.method ?? "GET") === "GET" ? 2 : 0);
  for (let attempt = 0; ; attempt++) {
    try {
      return await once(url, options);
    } catch (err) {
      if (attempt >= retries || !retryable(err)) throw err;
      options.onRetry?.(attempt + 1);
      await sleep(backoffMs(attempt), options.signal);
    }
  }
}

export interface Problem {
  title: string;
  detail: string;
}

/** What to tell the user about a failed request. */
export function describe(err: unknown): Problem {
  if (err instanceof TimeoutError) {
    return {
      title: "The shop is taking too long to answer",
      detail: `It didn't answer within ${String(err.ms / 1000)} seconds.`,
    };
  }
  if (err instanceof NetworkError) {
    return { title: "Can't reach the shop", detail: "Check your connection and try again." };
  }
  if (err instanceof BadResponseError) {
    return {
      title: "The answer got cut off",
      detail: "Part of the response went missing on the way. Try again.",
    };
  }
  if (err instanceof HttpError) {
    if (err.status === 429) {
      return {
        title: "Lots of people are shopping right now",
        detail: "Wait a moment and try again.",
      };
    }
    if (err.status >= 500) {
      return {
        title: "Something went wrong on our side",
        detail: `The server answered ${String(err.status)}.`,
      };
    }
    const message =
      typeof err.body === "object" && err.body !== null && "error" in err.body
        ? String(err.body.error)
        : `The server answered ${String(err.status)}.`;
    return { title: "That didn't work", detail: message };
  }
  return { title: "Something went wrong", detail: String(err) };
}
