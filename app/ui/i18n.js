// Translations: i18n/<culture>.json come from the C# app's .resx files (tools/resx_to_json.py);
// strings.json holds the texts only this app has, for every language.

const RIGHT_TO_LEFT = ['ar', 'fa', 'he', 'ur'];
const fetchJson = (path) => fetch(path).then((response) => response.json());
const appStrings = fetchJson('strings.json');

let strings = {};
let english = {};
let locale = 'en';

export const languages = () => fetchJson('i18n/languages.json');

/** Loads `wanted` (empty: the system's language), else its language in another region, else English. */
export async function useLanguage(wanted) {
  const available = await languages();
  const code = wanted || navigator.language || 'en';
  const language = code.split('-')[0].toLowerCase();
  const chosen =
    available.find((c) => c.toLowerCase() === code.toLowerCase()) ??
    available.find((c) => c.split('-')[0] === language) ??
    'en';
  const [base, own, englishBase] = await Promise.all([fetchJson(`i18n/${chosen}.json`), appStrings, fetchJson('i18n/en.json')]);
  english = { ...englishBase, ...own.en };
  strings = { ...base, ...own[chosen] };
  // Latin digits in every language, as in the times, sizes and codec names typed and shown beside them.
  locale = `${chosen}-u-nu-latn`;
  document.documentElement.lang = chosen;
  document.documentElement.dir = RIGHT_TO_LEFT.includes(chosen.split('-')[0]) ? 'rtl' : 'ltr';
  translate(document);
  return chosen;
}

export const currentLocale = () => locale;

/** Fills `data-i18n` (text) and `data-i18n-title` (tooltip) elements under `root`. */
export function translate(root) {
  for (const element of root.querySelectorAll('[data-i18n]')) element.textContent = t(element.dataset.i18n);
  for (const element of root.querySelectorAll('[data-i18n-title]')) element.title = t(element.dataset.i18nTitle);
}

/** `items` joined by the language's comma; each is isolated, so a list of Latin names reads right to left in Arabic. */
export const list = (items) => items.map((item) => `⁨${item}⁩`).join(t('ListSeparator'));

/** The text for `key`, with `{0}`, `{1}`... replaced by `values`. */
export function t(key, ...values) {
  const text = strings[key] ?? english[key] ?? key;
  // Each value is isolated, so ".txt" or a file name keeps its own direction in Arabic text.
  return text.replace(/\{(\d+)\}/g, (_, index) => (index in values ? `\u2068${values[index]}\u2069` : ''));
}

/** A file size in the user's language: 980 KB, 12,4 MB. */
export function formatSize(bytes) {
  const units = ['byte', 'kilobyte', 'megabyte', 'gigabyte'];
  let unit = 0;
  while (bytes >= 1000 && unit < units.length - 1) {
    bytes /= 1000;
    unit++;
  }
  const format = new Intl.NumberFormat(locale, { style: 'unit', unit: units[unit], maximumFractionDigits: unit < 2 ? 0 : 1 });
  return format.format(bytes);
}

/** 0.45 as 45 % / %45 / ٤٥٪, as the language writes it. */
export const formatPercent = (fraction) => new Intl.NumberFormat(locale, { style: 'percent' }).format(fraction);
