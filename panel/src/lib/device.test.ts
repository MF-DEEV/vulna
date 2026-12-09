import { describe, expect, test } from "bun:test";
import {
  addressOf,
  cornerRadius,
  fitScale,
  frameMessage,
  frameOrigin,
  frameOutOfReach,
  resolveAddress,
  screenSize,
} from "./device";

describe("frameOrigin", () => {
  test("follows the panel's host while it reaches the frontend", () => {
    expect(frameOrigin("http://127.0.0.1:8070", { hostname: "localhost" })).toBe(
      "http://localhost:8070",
    );
    expect(frameOrigin("http://127.0.0.1:8070", { hostname: "127.0.0.1" })).toBe(
      "http://127.0.0.1:8070",
    );
    expect(frameOrigin("http://[::1]:8070", { hostname: "[::1]" })).toBe("http://[::1]:8070");
    expect(frameOrigin("http://[::1]:8070", { hostname: "localhost" })).toBe(
      "http://localhost:8070",
    );
  });

  test("keeps to the frontend's address family on loopback", () => {
    expect(frameOrigin("http://127.0.0.1:8070", { hostname: "[::1]" })).toBe(
      "http://127.0.0.1:8070",
    );
    expect(frameOrigin("http://[::1]:8070", { hostname: "127.0.0.1" })).toBe("http://[::1]:8070");
  });

  test("uses the panel's host when the frontend listens everywhere", () => {
    expect(frameOrigin("http://0.0.0.0:8070", { hostname: "192.168.1.20" })).toBe(
      "http://192.168.1.20:8070",
    );
    expect(frameOrigin("http://0.0.0.0:8070", { hostname: "[::1]" })).toBe("http://127.0.0.1:8070");
    expect(frameOrigin("http://[::]:8070", { hostname: "localhost" })).toBe(
      "http://localhost:8070",
    );
  });

  test("keeps its own address otherwise", () => {
    expect(frameOrigin("http://127.0.0.1:8070", { hostname: "192.168.1.20" })).toBe(
      "http://127.0.0.1:8070",
    );
    expect(frameOrigin("http://192.168.1.5:8070", { hostname: "localhost" })).toBe(
      "http://192.168.1.5:8070",
    );
    expect(frameOrigin("http://127.0.0.1:80", { hostname: "127.0.0.1" })).toBe("http://127.0.0.1");
    expect(frameOrigin("not a url", { hostname: "localhost" })).toBeNull();
  });

  test("knows when another device can't reach a loopback frontend", () => {
    expect(frameOutOfReach("http://127.0.0.1:8070", { hostname: "192.168.1.20" })).toBe(true);
    expect(frameOutOfReach("http://127.0.0.1:8070", { hostname: "localhost" })).toBe(false);
    expect(frameOutOfReach("http://0.0.0.0:8070", { hostname: "192.168.1.20" })).toBe(false);
    expect(frameOutOfReach("http://0.0.0.0:8070", { hostname: "[fe80::1]" })).toBe(true);
    expect(frameOutOfReach("http://0.0.0.0:8070", { hostname: "[::1]" })).toBe(false);
  });
});

describe("addresses", () => {
  const origin = "http://localhost:8070";

  test("shows paths on the frontend and whole URLs elsewhere", () => {
    expect(addressOf("http://localhost:8070/a/b?c=1#d", origin)).toBe("/a/b?c=1#d");
    expect(addressOf("https://accounts.example/login", origin)).toBe(
      "https://accounts.example/login",
    );
    expect(addressOf("garbage", origin)).toBe("garbage");
  });

  test("resolves typed text to a path on the frontend", () => {
    expect(resolveAddress("/settings?tab=2", origin)).toBe("http://localhost:8070/settings?tab=2");
    expect(resolveAddress("settings", origin)).toBe("http://localhost:8070/settings");
    expect(resolveAddress("  ", origin)).toBe("http://localhost:8070/");
    expect(resolveAddress("http://localhost:5173/cart#top", origin)).toBe(
      "http://localhost:8070/cart#top",
    );
  });

  test("never leaves the frontend", () => {
    expect(resolveAddress("//evil.example/x", origin)).toBe("http://localhost:8070/evil.example/x");
    expect(resolveAddress("/\\evil.example", origin)).toBe("http://localhost:8070/evil.example");
    expect(resolveAddress("/\t/evil.example/x", origin)).toBe(
      "http://localhost:8070/evil.example/x",
    );
    expect(resolveAddress("javascript:alert(1)", origin)).toBe(
      "http://localhost:8070/javascript:alert(1)",
    );
  });
});

describe("screen", () => {
  test("rotates presets and fits them", () => {
    expect(screenSize("phone", false)).toEqual({ width: 390, height: 844 });
    expect(screenSize("phone", true)).toEqual({ width: 844, height: 390 });
    expect(screenSize("fill", true)).toBeNull();
    expect(fitScale({ width: 390, height: 844 }, { width: 1000, height: 1000 })).toBe(1);
    expect(fitScale({ width: 390, height: 844 }, { width: 1000, height: 422 })).toBe(0.5);
    expect(fitScale({ width: 390, height: 844 }, { width: 0, height: 0 })).toBe(0.1);
  });

  test("reads only Vulna's frame messages about the frontend", () => {
    const origin = "http://localhost:8070";
    const msg = (data: unknown) => frameMessage(data, origin);
    expect(msg({ type: "vulna:frame", href: "http://localhost:8070/a" })).toBe(
      "http://localhost:8070/a",
    );
    expect(msg({ type: "vulna:frame", href: "javascript:alert(1)" })).toBeNull();
    expect(msg({ type: "vulna:frame", href: "http://example.com/" })).toBeNull();
    expect(msg({ type: "other", href: "http://localhost:8070/" })).toBeNull();
    expect(msg({ type: "vulna:frame", href: 1 })).toBeNull();
    expect(msg("vulna:frame")).toBeNull();
    expect(msg(null)).toBeNull();
  });
});

describe("cornerRadius", () => {
  test("shrinks with the screen, not below 12 px", () => {
    expect(cornerRadius("phone", 1)).toBe(46);
    expect(cornerRadius("phone", 0.5)).toBe(23);
    expect(cornerRadius("phone", 0.1)).toBe(12);
    expect(cornerRadius("tablet", 0.25)).toBe(12);
  });
  test("a laptop stays at its own radius and Fill has none", () => {
    expect(cornerRadius("laptop", 0.3)).toBe(10);
    expect(cornerRadius("fill", 1)).toBe(0);
  });
});
