// The recipe column: what happens to the selected files, step by step, and the Convert button.
// Edits change the selected files' own copies of the recipe; Save recipe writes one back.

import { element } from './dom.js';
import { defaultsOf, stepEditor, stepList, summaryText } from './editors.js';
import { t } from './i18n.js';
import { data, save } from './store.js';
import * as studio from './studio.js';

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
  const select = element('select', { className: 'recipe-picker', ariaLabel: t('RecipeTitle') }, ...common.map((name) => element('option', { value: name, textContent: name })));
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
    parts.push(where);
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

/** Redraws the column. */
export function render() {
  const files = studio.selected();
  shown = files[0] ?? null;
  const recipe = shown?.recipe ?? null;
  const locked = !shown || Boolean(shown.job);
  const head = element('header', { className: 'column-head' }, element('h2', { textContent: t('RecipeTitle') }));
  if (shown) head.append(picker(files));
  const body = element('div', { className: 'recipe-body' });
  if (recipe) body.append(...stepList(recipe, { apply, open, toggle, redraw: render, locked }));
  column.replaceChildren(head, body, footer(recipe, locked));
}

studio.events.addEventListener('files', render);
studio.events.addEventListener('select', () => {
  open = null;
  render();
});
studio.events.addEventListener('file', (event) => {
  // A converting file's progress changes nothing here; a new recipe does.
  if (!editing && studio.selection.has(event.detail) && !studio.byId(event.detail)?.job) render();
});
