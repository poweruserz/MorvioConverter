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
