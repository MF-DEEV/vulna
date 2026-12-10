import { describe, expect, test } from "bun:test";
import { IconChevronRight, IconPlayerPlay, IconPower, IconRoute } from "@tabler/icons-solidjs";
import { commandIcon, matchCommands, type Command } from "./CommandPalette";
import { MODULE_ICON } from "./ui/moduleIcons";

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
  test("finds the tour by the words people type", () => {
    const withTour = [...commands, cmd("tour", "Start the tour")];
    for (const query of ["tour", "start tour", "TOUR"]) {
      expect(matchCommands(withTour, query).map((c) => c.id)).toEqual(["tour"]);
    }
  });
  test("hides disabled commands and lists everything for an empty query", () => {
    expect(matchCommands(commands, "arm")).toEqual([]);
    expect(matchCommands(commands, "").length).toBe(3);
  });
});

describe("commandIcon", () => {
  test("picks an icon from the command's id", () => {
    expect(commandIcon("add-error")).toBe(MODULE_ICON.error);
    expect(commandIcon("add-mutate")).toBe(MODULE_ICON.mutate);
    expect(commandIcon("scenario-play-ride")).toBe(IconPlayerPlay);
    expect(commandIcon("toggle-LAT-01")).toBe(IconPower);
    expect(commandIcon("tour")).toBe(IconRoute);
  });
  test("falls back to a chevron", () => {
    expect(commandIcon("something-new")).toBe(IconChevronRight);
    expect(commandIcon("add-unknown")).toBe(IconChevronRight);
  });
});
