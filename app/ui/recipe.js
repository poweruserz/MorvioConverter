// The recipe column: what happens to the selected files, step by step, and the Convert button.
// Edits change the selected files' own copies of the recipe; Save recipe writes one back.

import { element, icon, iconButton } from './dom.js';
import { formatSize, t } from './i18n.js';
import { addable, addStep, clearStep, FIELDS, fieldsOf, stepsOf, summary } from './steps.js';
import { data, save } from './store.js';
import * as studio from './studio.js';

const column = document.getElementById('recipe');
const NAMES = { resize: 'StepResize', rotate: 'StepRotate', format: 'StepFormat', sound: 'StepSound', fit: 'StepFit', custom: 'StepCustom' };
const FIXED = ['format', 'save'];
let open = null;
let editing = false;
let shown = null;

const defaultsOf = (recipe) => data.type_settings[recipe.output] ?? {};
const label = (key) => t(key).replace(/\s*:\s*$/, '');

function summaryText(step, recipe) {
  const { key, values, bytes } = summary(step, recipe, defaultsOf(recipe));
  return t(key, ...(bytes ? values.map(formatSize) : values));
}

/** The selected files an edit reaches: waiting ones with the shown recipe's output type. */
const targets = () => studio.selected().filter((file) => !file.job && file.recipe?.output === shown.recipe.output);

function edit(change) {
  const files = targets();
  for (const file of files) change(file.recipe, defaultsOf(file.recipe));
  editing = true;
  studio.edited(files.map((file) => file.id));
  editing = false;
}

function field(key, control, title) {
  return element('label', { className: 'field', title: title ? t(title) : '' }, element('span', { className: 'field-label', textContent: label(key) }), control);
}

function control(key, recipe, refresh) {
  const spec = FIELDS[key];
  const value = recipe.settings[key];
  const set = (next) => {
    edit((each) => (each.settings[key] = next));
    refresh();
  };
  if (spec.check) {
    const box = element('input', { type: 'checkbox', className: 'switch', checked: value });
    box.addEventListener('change', () => set(box.checked));
    return element('label', { className: 'field check' }, element('span', { className: 'field-label', textContent: label(spec.label) }), box);
  }
  if (spec.text) {
    const input = element('input', { type: 'text', value, dir: 'ltr', spellcheck: false });
    input.addEventListener('input', () => set(input.value));
    return field(spec.label, input, spec.title);
  }
  if (spec.options) {
    const options = spec.options(recipe.output);
    const select = element('select', {}, ...options.map(([v, k]) => element('option', { value: v, textContent: t(k) })));
    select.value = value;
    select.addEventListener('change', () => {
      set(typeof options[0][0] === 'number' ? Number(select.value) : select.value);
      if (key === 'audio_encoding_mode') render(); // the bitrate range depends on it
    });
    return field(spec.label, select, spec.title);
  }
  const [min, max] = spec.range(recipe.output, recipe.settings);
  const show = spec.show ?? String;
  const slider = element('input', { type: 'range', min, max, step: spec.step ?? 1, value });
  const output = element('output', { textContent: show(value), dir: 'ltr' });
  slider.addEventListener('input', () => {
    set(Number(slider.value));
    output.textContent = show(Number(slider.value));
  });
  return field(spec.label, element('span', { className: 'slider' }, slider, output), spec.title);
}

function editor(step, recipe, refresh, disabled) {
  const box = element('div', { className: 'step-editor' });
  if (step === 'save') {
    const input = element('input', { type: 'text', value: recipe.template, dir: 'ltr', spellcheck: false, title: t('OutputFilePathTemplateHelp') });
    input.addEventListener('input', () => {
      edit((each) => (each.template = input.value));
      refresh();
    });
    box.append(field('FileNameTemplate', input));
  } else {
    box.append(...fieldsOf(step, defaultsOf(recipe)).map((key) => control(key, recipe, refresh)));
  }
  if (disabled) for (const input of box.querySelectorAll('input, select')) input.disabled = true;
  return box;
}

function stepRow(step, number, recipe, locked) {
  const text = element('span', { className: 'step-summary', textContent: summaryText(step, recipe) });
  const refresh = () => (text.textContent = summaryText(step, recipe));
  const head = element(
    'button',
    { type: 'button', className: 'step-head', ariaExpanded: String(open === step) },
    element('span', { className: 'step-number', textContent: number }),
    element('span', { className: 'step-text' }, element('span', { className: 'step-name', textContent: t(NAMES[step]) }), text),
  );
  head.addEventListener('click', () => {
    open = open === step ? null : step;
    render();
  });
  const row = element('li', { className: 'step' }, head);
  row.dataset.step = step;
  if (open === step) row.classList.add('open');
  if (!locked && !FIXED.includes(step)) {
    row.append(
      iconButton(
        'x',
        t('RemoveStep'),
        () => {
          edit((each, defaults) => clearStep(step, each, defaults));
          if (open === step) open = null;
          render();
        },
        { iconOnly: true, className: 'ghost step-remove' },
      ),
    );
  }
  if (open === step) row.append(editor(step, recipe, refresh, locked));
  return row;
}

function addMenu(recipe) {
  // shortcut: the core has no target size yet; offer fit once Settings has `target_size`.
  const steps = addable(recipe, defaultsOf(recipe)).filter((step) => step !== 'fit');
  if (!steps.length) return [];
  const menu = element('div', { className: 'add-menu', hidden: true }, ...steps.map((step) =>
    element('button', {
      type: 'button',
      className: 'ghost',
      textContent: t(NAMES[step]),
      onclick: () => {
        edit((each, defaults) => addStep(step, each, defaults));
        open = step;
        render();
      },
    }),
  ));
  const toggle = element('button', { type: 'button', className: 'add-step', ariaExpanded: 'false' }, icon('plus'), element('span', { textContent: t('AddStep') }));
  toggle.addEventListener('click', () => {
    menu.hidden = !menu.hidden;
    toggle.ariaExpanded = String(!menu.hidden);
  });
  return [toggle, menu];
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
    where.addEventListener('click', () => {
      open = open === 'save' ? null : 'save';
      render();
    });
    parts.push(where);
    if (open === 'save') parts.push(editor('save', recipe, () => (place.textContent = summaryText('save', recipe)), locked));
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
  const head = element('header', { className: 'column-head' }, element('h2', { textContent: t('RecipeTitle') }));
  if (shown) head.append(picker(files));
  const body = element('div', { className: 'recipe-body' });
  const locked = !shown || Boolean(shown.job);
  if (recipe) {
    const steps = stepsOf(recipe, defaultsOf(recipe)).filter((step) => step !== 'save');
    body.append(element('ol', { className: 'steps' }, ...steps.map((step, index) => stepRow(step, index + 1, recipe, locked))));
    if (!locked) body.append(...addMenu(recipe));
  }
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
