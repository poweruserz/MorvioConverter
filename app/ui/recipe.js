// The recipe column: what happens to the selected files, step by step, and the Convert button.
// Edits change the selected files' own copies of the recipe; Save recipe writes one back.

import { element, iconButton } from './dom.js';
import { defaultsOf, stepEditor, stepList, summaryText } from './editors.js';
import { currentLocale, formatSize, t } from './i18n.js';
import { data, save } from './store.js';
import * as studio from './studio.js';
import { kindLabel, recipeGroups } from './studio-pure.js';
import { formatTime, parseTime } from './timecode.js';

const column = document.getElementById('recipe');
let open = null;
let editing = false;
let shown = null;

/** The selected files an edit reaches: waiting ones with the shown recipe's output type. */
const targets = () => studio.selected().filter((file) => !file.job && file.recipe?.output === shown.recipe.output);

function apply(change) {
  const files = targets();
  for (const file of files) change(file.recipe, defaultsOf(file.recipe));
  editing = true;
  studio.edited(files.map((file) => file.id));
  editing = false;
}

function toggle(step) {
  open = open === step ? null : step;
  render();
}

function picker(files) {
  const common = files.slice(1).reduce((names, file) => names.filter((name) => file.names.includes(name)), files[0].names);
  if (!common.length) return element('p', { className: 'muted recipe-none', textContent: t('RecipeNoCommon') });
  const same = files.every((file) => file.recipeName === files[0].recipeName);
  const outputOf = (name) => data.presets.find((preset) => preset.name === name)?.output ?? '';
  const groups = recipeGroups(common.map((name) => ({ name, output: outputOf(name) })));
  // Full names: a closed picker shows only the option, and "Convert to MP4" alone could be either.
  const options = groups.map((group) =>
    element('optgroup', { label: group.kind ? t(kindLabel(group.kind)) : group.folder }, ...group.items.map(({ recipe }) => element('option', { value: recipe.name, textContent: recipe.name }))),
  );
  const select = element('select', { className: 'recipe-picker', ariaLabel: t('RecipeTitle') }, ...options);
  if (!same) select.prepend(element('option', { value: '', textContent: '—', disabled: true }));
  select.value = same ? files[0].recipeName : '';
  select.disabled = files.some((file) => file.job);
  select.addEventListener('change', () => studio.setRecipe(files.map((file) => file.id), select.value));
  return select;
}

function saveForm(recipe) {
  const name = element('input', { type: 'text', value: shown.recipeName, dir: 'auto', ariaLabel: t('RecipeName') });
  const error = element('span', { className: 'error' });
  const form = element('form', { className: 'save-recipe' }, name, element('button', { type: 'submit', textContent: t('Save') }), error);
  form.addEventListener('submit', async (event) => {
    event.preventDefault();
    const wanted = name.value.trim();
    if (!wanted) return name.focus();
    const files = targets().filter((file) => file.edited || file.recipeName !== wanted);
    const copy = { ...structuredClone(recipe), name: wanted };
    const index = data.presets.findIndex((preset) => preset.name === wanted);
    if (index < 0) data.presets.push(copy);
    else data.presets[index] = copy;
    try {
      await save();
    } catch (message) {
      error.textContent = String(message);
      return;
    }
    for (const file of files) if (!file.names.includes(wanted)) file.names.push(wanted);
    studio.setRecipe(files.map((file) => file.id), wanted);
  });
  return form;
}

/** The selected file's estimated size: "≈ 24,6 MB", a refused target size, or nothing yet. */
function estimateLine() {
  const chosen = studio.selected();
  const file = chosen.length === 1 && !chosen[0].job ? chosen[0] : null;
  const value = element('span', { className: 'estimate-value' });
  const line = element('div', { className: 'estimate', ariaLive: 'polite' }, element('span', { className: 'muted', textContent: t('EstimateTitle') }), value);
  const estimate = file?.estimate;
  if (estimate?.needed) {
    line.classList.add('refused');
    value.textContent = t('FitImpossible', formatSize(estimate.needed));
  } else if (estimate?.bytes) {
    value.textContent = `≈ ${formatSize(estimate.bytes)}`;
  } else if (estimate === null) {
    value.textContent = '…';
  } else {
    line.hidden = true;
  }
  return line;
}

function footer(recipe, locked) {
  const count = studio.waiting().length;
  const convert = element(
    'button',
    { type: 'button', className: 'primary convert', disabled: count === 0, onclick: studio.convertAll },
    element('span', { textContent: t('ConvertButton') }),
    element('span', { className: 'convert-count', textContent: t('ConvertCount', count) }),
  );
  const parts = [];
  if (recipe) {
    const place = element('span', { className: 'save-to-value', textContent: summaryText('save', recipe) });
    const where = element('button', { type: 'button', className: 'save-to', ariaExpanded: String(open === 'save') }, element('span', { className: 'muted', textContent: t('SaveTo') }), place);
    where.addEventListener('click', () => toggle('save'));
    parts.push(where, estimateLine());
    if (open === 'save') parts.push(stepEditor('save', recipe, { apply, locked, redraw: render, refresh: () => (place.textContent = summaryText('save', recipe)) }));
  }
  parts.push(convert);
  if (recipe && !locked) {
    const saveRecipe = element('button', { type: 'button', className: 'ghost link', textContent: t('SaveRecipe') });
    saveRecipe.addEventListener('click', () => saveRecipe.replaceWith(saveForm(recipe)));
    parts.push(saveRecipe);
  }
  return element('footer', { className: 'recipe-foot' }, ...parts);
}

/** A typed time of the trim; text that is not a time puts the old one back. */
function timeField(labelKey, seconds, change, locked) {
  const input = element('input', { className: 'time', value: formatTime(seconds, currentLocale()), ariaLabel: t(labelKey), title: t(labelKey), spellcheck: false, disabled: locked });
  input.addEventListener('change', () => {
    const at = parseTime(input.value, currentLocale());
    if (at === null) input.value = formatTime(seconds, currentLocale());
    else change(at);
  });
  return input;
}

/** The selected file's own changes: its trim, with its start and end to type and a button to drop it. */
function thisFile(file) {
  const { start, length } = file.trim;
  const end = start + length;
  const locked = Boolean(file.job);
  const head = element('div', { className: 'trim-head' }, element('h3', { textContent: t('TrimTitle') }), element('span', { className: 'muted', textContent: t('ThisFile') }));
  if (!locked) head.append(iconButton('x', t('TrimClear'), () => studio.setTrim(file, null), { iconOnly: true, className: 'ghost' }));
  const row = element(
    'div',
    { className: 'trim-row' },
    timeField('TrimStart', start, (at) => studio.setTrim(file, at, end), locked),
    element('span', { className: 'muted', textContent: '–' }),
    timeField('TrimEnd', end, (at) => studio.setTrim(file, start, at), locked),
  );
  return element('section', { className: 'this-file' }, head, row);
}

/** Redraws the column. */
export function render() {
  const files = studio.selected();
  shown = files[0] ?? null;
  const recipe = shown?.recipe ?? null;
  const locked = !shown || Boolean(shown.job);
  const head = element('header', { className: 'column-head' }, element('h2', { textContent: t('RecipeTitle') }));
  if (shown) head.append(picker(files));
  const body = element('div', { className: 'recipe-body' });
  if (files.length === 1 && shown.trim && studio.canTrim(shown)) body.append(thisFile(shown));
  if (recipe) body.append(...stepList(recipe, { apply, open, toggle, redraw: render, locked }));
  column.replaceChildren(head, body, footer(recipe, locked));
}

studio.events.addEventListener('files', render);
studio.events.addEventListener('select', () => {
  open = null;
  render();
});
studio.events.addEventListener('estimate', () => column.querySelector('.estimate')?.replaceWith(estimateLine()));
studio.events.addEventListener('trim', (event) => {
  if (!studio.selection.has(event.detail)) return;
  // While a handle is dragged only the trim line changes.
  const line = column.querySelector('.this-file');
  const file = studio.byId(event.detail);
  if (line && file.trim) line.replaceWith(thisFile(file));
  else render();
});
// The selected file starting or finishing locks or frees its recipe.
studio.events.addEventListener('moved', (event) => studio.selection.has(event.detail) && render());
studio.events.addEventListener('file', (event) => {
  // A converting file's progress changes nothing here; a new recipe does.
  if (!editing && studio.selection.has(event.detail) && !studio.byId(event.detail)?.job) render();
});
