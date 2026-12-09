import {
  IconAlertTriangle,
  IconBraces,
  IconClockHour4,
  IconGauge,
  IconHourglass,
  IconScissors,
  IconWifiOff,
} from "@tabler/icons-solidjs";
import type { ModuleKind } from "../../bindings/ModuleKind";
import type { Icon } from "./StatusChip";

/** An icon per module, the same in the Rack, the drawer and the palette. */
export const MODULE_ICON: Record<ModuleKind, Icon> = {
  latency: IconClockHour4,
  error: IconAlertTriangle,
  drop: IconScissors,
  timeout: IconHourglass,
  bandwidth: IconGauge,
  offline: IconWifiOff,
  mutate: IconBraces,
};
