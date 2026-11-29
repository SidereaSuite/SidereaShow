// The start of the exposure in the time zone of this computer. The backend sends DATE-OBS as an ISO time in UTC (it has no time zone
// database), the window turns it into `2026-11-21 23:41` with Intl.

// One formatter per time zone: building it costs about a millisecond and the panel asks on every filter keystroke.
const formatters = new Map<string, Intl.DateTimeFormat>();

function formatter(timeZone: string | undefined): Intl.DateTimeFormat {
  const key = timeZone ?? "";
  let found = formatters.get(key);
  if (!found) {
    found = new Intl.DateTimeFormat("en-GB", { year: "numeric", month: "2-digit", day: "2-digit", hour: "2-digit", minute: "2-digit", hourCycle: "h23", timeZone });
    formatters.set(key, found);
  }
  return found;
}

/** `2026-11-21T22:41:07.512Z` as `2026-11-21 23:41` in the local time zone (or `timeZone`, for tests); text that is no time stays as it is. */
export function formatLocalTime(iso: string, timeZone?: string): string {
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) return iso;
  const parts = formatter(timeZone).formatToParts(date);
  const get = (type: Intl.DateTimeFormatPartTypes): string => parts.find((part) => part.type === type)?.value ?? "";
  return `${get("year")}-${get("month")}-${get("day")} ${get("hour")}:${get("minute")}`;
}
