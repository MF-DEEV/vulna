import { describe, expect, test } from "bun:test";
import { matchCommands, type Command } from "./CommandPalette";

const cmd = (id: string, label: string, disabled = false): Command => ({
  id,
  label,
  hint: "rack",
  disabled,
  run: () => undefined,
});

describe("matchCommands", () => {
  const commands = [
    cmd("a", "Add an Error module"),
    cmd("b", "Add a Latency module"),
    cmd("c", "Turn LAT-02 off"),
    cmd("d", "Arm Vulna", true),
  ];
  test("matches every word anywhere, case-insensitive", () => {
    expect(matchCommands(commands, "add error").map((c) => c.id)).toEqual(["a"]);
    expect(matchCommands(commands, "  lat-02 TURN ").map((c) => c.id)).toEqual(["c"]);
    expect(matchCommands(commands, "add").map((c) => c.id)).toEqual(["a", "b"]);
  });
  test("hides disabled commands and lists everything for an empty query", () => {
    expect(matchCommands(commands, "arm")).toEqual([]);
    expect(matchCommands(commands, "").length).toBe(3);
  });
});
