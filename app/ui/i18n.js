// Translations: i18n/<culture>.json, made from the C# app's .resx files by tools/resx_to_json.py.

const RIGHT_TO_LEFT = ['ar', 'fa', 'he', 'ur'];
const fetchJson = (path) => fetch(path).then((response) => response.json());

let strings = {};
let english = {};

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
  [english, strings] = await Promise.all([fetchJson('i18n/en.json'), fetchJson(`i18n/${chosen}.json`)]);
  document.documentElement.lang = chosen;
  document.documentElement.dir = RIGHT_TO_LEFT.includes(chosen.split('-')[0]) ? 'rtl' : 'ltr';
  translate(document);
  return chosen;
}

/** Fills `data-i18n` (text) and `data-i18n-title` (tooltip) elements under `root`. */
export function translate(root) {
  for (const element of root.querySelectorAll('[data-i18n]')) element.textContent = t(element.dataset.i18n);
  for (const element of root.querySelectorAll('[data-i18n-title]')) element.title = t(element.dataset.i18nTitle);
}

/** The text for `key`, with `{0}`, `{1}`... replaced by `values`. */
export function t(key, ...values) {
  const text = strings[key] ?? english[key] ?? key;
  return text.replace(/\{(\d+)\}/g, (_, index) => values[index] ?? '');
}
