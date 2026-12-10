import type { Scene } from "../lib/scene.ts";
import * as device from "./device.ts";
import * as mobile from "./mobile.ts";
import * as monitor from "./monitor.ts";
import * as scenarios from "./scenarios.ts";
import * as terminal from "./terminal.ts";
import * as modules from "./modules.ts";
import * as rack from "./rack.ts";
import * as report from "./report.ts";
import * as tour from "./tour.ts";

export const scenes: Scene[] = [
  tour.tour,
  terminal.cli,
  monitor.hero,
  monitor.dashboard,
  monitor.log,
  monitor.palette,
  rack.add,
  rack.edit,
  rack.save,
  rack.conflict,
  modules.latency,
  modules.bandwidth,
  modules.error,
  modules.timeout,
  modules.drop,
  modules.offline,
  rack.mutate,
  scenarios.player,
  scenarios.editor,
  scenarios.share,
  device.frame,
  device.browser,
  device.screenshots,
  mobile.android,
  mobile.ios,
  device.drawer,
  terminal.run,
  report.report,
  terminal.playwright,
  terminal.exports,
  terminal.api,
];
