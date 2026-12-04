// The Recipes view: every saved recipe, its steps and its details. Edits wait for the save bar.

import { element, iconButton } from './dom.js';
import { defaultsOf, field, label, stepList } from './editors.js';
import { INPUT_GROUPS } from './formats.js';
import { t } from './i18n.js';
import { groupNeighbour, kindLabel, recipeGroups } from './studio-pure.js';
import { changed, data } from './store.js';

const view = document.getElementById('view-recipes');
let selected = 0;
let open = null;

// Inputs each output type can take: those of the default presets with that output.
const compatible = {};
for (const preset of data.defaults) {
  compatible[preset.output] = new Set([...(compatible[preset.output] ?? []), ...preset.inputs]);
}

const folderOf = (name) => name.slice(0, Math.max(0, name.lastIndexOf('/')));
const baseOf = (name) => name.slice(name.lastIndexOf('/') + 1);
const joinName = (folder, base) => (folder.trim() ? `${folder.trim()}/${base}` : base);
const tag = (output) => element('span', { className: 'format-tag', textContent: output.toUpperCase() });

function renderList() {
  const list = view.querySelector('.recipe-list');
  const groups = recipeGroups(data.presets);
  // The arrow keys follow the list as shown, not the file's order.
  const order = groups.flatMap((group) => group.items.map(({ recipe }) => data.presets.indexOf(recipe)));
  const items = groups.flatMap((group) => [
    element('li', { className: 'list-folder', role: 'presentation', textContent: group.kind ? t(kindLabel(group.kind)) : group.folder }),
    ...group.items.map(({ recipe, text }) => {
      const index = data.presets.indexOf(recipe);
      const item = element('li', { className: 'in-folder', role: 'option', ariaSelected: String(index === selected), tabIndex: index === selected ? 0 : -1 }, tag(recipe.output), element('span', { className: 'recipe-label', textContent: text }));
      item.addEventListener('click', () => choose(index));
      item.addEventListener('keydown', (event) => {
        const step = { ArrowDown: 1, ArrowUp: -1 }[event.key];
        const next = order[order.indexOf(index) + (step ?? 0)];
        if (step && next !== undefined) {
          event.preventDefault();
          choose(next);
          list.querySelector('[aria-selected="true"]')?.focus();
        }
      });
      return item;
    }),
  ]);
  list.replaceChildren(...items);
}

function choose(index) {
  if (index !== selected) open = null;
  selected = index;
  renderList();
  renderForm();
}

function apply(change) {
  const preset = data.presets[selected];
  change(preset, defaultsOf(preset));
  changed();
}

function toggle(step) {
  open = open === step ? null : step;
  renderForm();
}

function text(value, onInput, props = {}) {
  const input = element('input', { type: 'text', value, ...props });
  input.addEventListener('input', () => onInput(input.value));
  return input;
}

function inputChips(preset) {
  const allowed = new Set([...(compatible[preset.output] ?? []), ...preset.inputs]);
  const known = new Set(INPUT_GROUPS.flatMap(([, , exts]) => exts));
  const groups = [...INPUT_GROUPS, ['StringMiscName', 'other', [...allowed].filter((ext) => !known.has(ext))]]
    .map(([key, , exts]) => [key, exts.filter((ext) => allowed.has(ext))])
    .filter(([, exts]) => exts.length);
  const chip = (ext) => {
    const box = element('input', { type: 'checkbox', checked: preset.inputs.includes(ext) });
    box.addEventListener('change', () => {
      preset.inputs = box.checked ? [...preset.inputs, ext] : preset.inputs.filter((each) => each !== ext);
      changed();
    });
    return element('label', { className: 'chip' }, box, element('span', { textContent: ext }));
  };
  return element(
    'fieldset',
    { className: 'inputs' },
    element('legend', { className: 'field-label', textContent: t('InputFormats') }),
    ...groups.map(([key, exts]) => element('div', { className: 'input-group' }, element('span', { className: 'group-name', textContent: t(key) }), element('div', { className: 'chips' }, ...exts.map(chip)))),
  );
}

function details(preset) {
  const rename = (folder, base) => {
    preset.name = joinName(folder, base);
    changed();
    renderList();
    view.querySelector('.recipe-form h2 span:last-child').textContent = baseOf(preset.name);
  };
  const base = text(baseOf(preset.name), (value) => rename(folder.value, value), { dir: 'auto' });
  const folder = text(folderOf(preset.name), (value) => rename(value, base.value), { dir: 'auto' });
  const output = element('select', {}, ...Object.keys(data.type_settings).map((ext) => element('option', { value: ext, textContent: ext.toUpperCase() })));
  output.value = preset.output;
  output.addEventListener('change', () => {
    // As the C# app: a new output type starts from its own default settings.
    preset.output = output.value;
    preset.settings = structuredClone(data.type_settings[output.value]);
    preset.inputs = preset.inputs.filter((ext) => compatible[output.value]?.has(ext));
    open = null;
    changed();
    renderList();
    renderForm();
  });
  const template = text(preset.template, (value) => apply((each) => (each.template = value)), { dir: 'ltr', spellcheck: false });
  const rows = [
    element('div', { className: 'pair' }, field('RecipeName', base), field('RecipeFolder', folder)),
    element('div', { className: 'pair' }, field('OutputFormat', output), field('FileNameTemplate', template, 'OutputFilePathTemplateHelp')),
    inputChips(preset),
  ];
  if ('enable_ffmpeg_custom_command' in defaultsOf(preset)) {
    const custom = element('input', { type: 'checkbox', className: 'switch', checked: preset.settings.enable_ffmpeg_custom_command });
    custom.addEventListener('change', () => {
      apply((each) => (each.settings.enable_ffmpeg_custom_command = custom.checked));
      open = custom.checked ? 'custom' : null;
      renderForm();
    });
    rows.push(element('label', { className: 'field check', title: t('FFMPEGCustomArgumentsTooltip') }, element('span', { className: 'field-label', textContent: label('AdvancedMode') }), custom));
  }
  return element('div', { className: 'details' }, ...rows);
}

function renderForm() {
  const form = view.querySelector('.recipe-form');
  const preset = data.presets[selected];
  if (!preset) return form.replaceChildren(element('p', { className: 'muted', textContent: t('RecipeNone') }));
  form.replaceChildren(
    element('h2', {}, tag(preset.output), element('span', { textContent: baseOf(preset.name) })),
    element('section', {}, element('h3', { textContent: t('RecipeSteps') }), ...stepList(preset, { apply, open, toggle, redraw: renderForm, locked: false })),
    element('section', {}, element('h3', { textContent: t('RecipeDetails') }), details(preset)),
  );
}

function uniqueName(name) {
  let candidate = name;
  for (let n = 2; data.presets.some((preset) => preset.name === candidate); n++) candidate = `${name} (${n})`;
  return candidate;
}

function insert(preset) {
  data.presets.splice(selected + 1, 0, preset);
  changed();
  choose(selected + 1);
}

function move(step) {
  const presets = data.presets;
  // Past its neighbour in the list as shown: the one next to it in the file may sit in another group.
  const target = groupNeighbour(presets, selected, step);
  if (target < 0) return;
  [presets[selected], presets[target]] = [presets[target], presets[selected]];
  changed();
  choose(target);
}

/** Builds the view again: after the language changed or edits were discarded. */
export function render() {
  selected = Math.min(selected, data.presets.length - 1);
  const current = () => data.presets[selected];
  const tools = element(
    'div',
    { className: 'list-tools' },
    iconButton('plus', t('RecipeNew'), () => insert({ name: uniqueName(t('RecipeNew')), output: 'mp3', inputs: [], template: '(p)(f)', post_action: 'none', settings: structuredClone(data.type_settings.mp3) }), { iconOnly: true, className: 'ghost' }),
    iconButton('copy', t('RecipeDuplicate'), () => current() && insert({ ...structuredClone(current()), name: uniqueName(current().name) }), { iconOnly: true, className: 'ghost' }),
    iconButton('up', t('RecipeMoveUp'), () => move(-1), { iconOnly: true, className: 'ghost' }),
    iconButton('down', t('RecipeMoveDown'), () => move(1), { iconOnly: true, className: 'ghost' }),
    iconButton(
      'trash',
      t('RecipeDelete'),
      () => {
        if (!current()) return;
        data.presets.splice(selected, 1);
        changed();
        choose(Math.min(selected, data.presets.length - 1));
      },
      { iconOnly: true, className: 'ghost danger' },
    ),
  );
  view.replaceChildren(
    element('header', { className: 'view-header' }, element('h1', { textContent: t('NavPresets') })),
    data.notice ? element('p', { className: 'notice', textContent: data.notice }) : '',
    element(
      'div',
      { className: 'recipes-layout' },
      element('div', { className: 'recipe-side' }, element('ul', { className: 'recipe-list', role: 'listbox', ariaLabel: t('NavPresets') }), tools),
      element('div', { className: 'recipe-form' }),
    ),
  );
  renderList();
  renderForm();
}
