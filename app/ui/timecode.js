// Times on the stage: the playhead's timecode and the ruler's marks. Proportional figures, ASCII
// digits, and the locale's decimal sign; hours only when the time reaches one.

const pad = (number) => String(number).padStart(2, '0');

function clock(totalSeconds) {
  const hours = Math.floor(totalSeconds / 3600);
  const minutes = Math.floor((totalSeconds % 3600) / 60);
  const seconds = totalSeconds % 60;
  return hours ? `${hours}:${pad(minutes)}:${pad(seconds)}` : `${pad(minutes)}:${pad(seconds)}`;
}

/** `01:08,40` in Turkish, `01:08.40` in English: minutes, seconds and hundredths. */
export function formatTime(seconds, locale) {
  const hundredths = Math.round(Math.max(0, seconds) * 100);
  const decimal = new Intl.NumberFormat(locale).formatToParts(1.5).find((part) => part.type === 'decimal')?.value ?? '.';
  return `${clock(Math.floor(hundredths / 100))}${decimal}${pad(hundredths % 100)}`;
}

/** A ruler mark: `01:30`, `1:30:00`. */
export const formatTick = (seconds) => clock(Math.round(seconds));

const STEPS = [1, 2, 5, 10, 15, 30, 60, 120, 300, 600, 900, 1800, 3600, 7200];

/** Seconds between ruler marks: the shortest step that keeps eight marks or fewer. */
export const tickStep = (duration) => STEPS.find((step) => duration / step <= 8) ?? STEPS.at(-1);

/** Cuts shorter than this are taken as keeping the whole file. */
const SHORTEST = 0.1;

/**
 * The trim between `start` and `end` seconds, in order and inside the file, as the core takes it;
 * null when it keeps the whole file or almost nothing of it.
 */
export function clampTrim(start, end, duration) {
  const from = Math.min(Math.max(0, Math.min(start, end)), duration);
  const to = Math.min(Math.max(0, Math.max(start, end)), duration);
  if (to - from < SHORTEST || (from < 0.005 && duration - to < 0.005)) return null;
  return { start: from, length: to - from };
}

/** A typed time: `01:08,4` in Turkish, `1:02:03.5`, or plain seconds `90`. Null when unreadable. */
export function parseTime(text, locale) {
  const decimal = new Intl.NumberFormat(locale).formatToParts(1.5).find((part) => part.type === 'decimal')?.value ?? '.';
  const parts = text.trim().replace(decimal, '.').split(':');
  if (parts.length > 3 || parts.some((part) => !/^\d+(\.\d*)?$/.test(part))) return null;
  const numbers = parts.map(Number);
  // Minutes and seconds after the first field stay below 60.
  if (numbers.slice(1).some((number) => number >= 60)) return null;
  return numbers.reduce((total, number) => total * 60 + number, 0);
}

/** Calendar days, in local time, from the day of `seconds` (since 1970) to the day of `now`: 0 is today. */
export function daysAgo(seconds, now = new Date()) {
  const day = (date) => Date.UTC(date.getFullYear(), date.getMonth(), date.getDate());
  return Math.round((day(now) - day(new Date(seconds * 1000))) / 86_400_000);
}
