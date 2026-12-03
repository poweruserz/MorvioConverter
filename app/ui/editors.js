// Step editors shared by the Studio's recipe column and the Recipes view. Callers pass
// `apply(change)`, which runs `change(recipe, defaults)` on what they edit and records the edit.

import { element, icon, iconButton } from './dom.js';
import { formatSize, list, t } from './i18n.js';
import { addable, addStep, clearStep, FIELDS, fieldsOf, isVideo, stepsOf, summary } from './steps.js';
import { data } from './store.js';

const NAMES = { resize: 'StepResize', rotate: 'StepRotate', format: 'StepFormat', sound: 'StepSound', fit: 'StepFit', custom: 'StepCustom' };
const FIXED = ['format', 'save'];

/** The output type's default settings: which settings it has and their starting values. */
export const defaultsOf = (recipe) => data.type_settings[recipe.output] ?? {};
/** A label from the C# app's texts, without its trailing colon. */
export const label = (key) => t(key).replace(/\s*:\s*$/, '');

export function summaryText(step, recipe) {
  const { key, values, bytes, list: names } = summary(step, recipe, defaultsOf(recipe));
  if (names) return list(names);
  return t(key, ...(bytes ? values.map(formatSize) : values));
}

/** A labelled control; `title` is the key of its tooltip. */
export function field(key, control, title) {
  return element('label', { className: 'field', title: title ? t(title) : '' }, element('span', { className: 'field-label', textContent: label(key) }), control);
}

function control(key, recipe, { apply, refresh, redraw }) {
  const spec = FIELDS[key];
  const value = recipe.settings[key];
  const set = (next) => {
    apply((each) => (each.settings[key] = next));
    refresh();
  };
  if (spec.check) {
    const box = element('input', { type: 'checkbox', className: 'switch', checked: value });
    box.addEventListener('change', () => set(box.checked));
    return element('label', { className: 'field check', title: spec.title ? t(spec.title) : '' }, element('span', { className: 'field-label', textContent: label(spec.label) }), box);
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
      if (key === 'audio_encoding_mode') redraw(); // the bitrate range depends on it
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

const HEIGHTS = [2160, 1440, 1080, 720, 480];

/** How a video is resized: by the percentage below, or to fit within a height, which replaces it. */
function sizeMode(recipe, { apply, redraw }) {
  const select = element(
    'select',
    {},
    element('option', { value: 0, textContent: t('ResizeByPercent') }),
    ...HEIGHTS.map((height) => element('option', { value: height, textContent: t('ResizeFitHeight', height) })),
  );
  select.value = recipe.settings.video_max_height ?? 0;
  select.addEventListener('change', () => {
    const height = Number(select.value);
    apply((each) => {
      if (height) each.settings.video_max_height = height;
      else delete each.settings.video_max_height;
    });
    redraw();
  });
  return field('ResizeMode', select);
}

const TARGETS = [10_000_000, 25_000_000, 100_000_000];
const MB = 1_000_000;

/** The size to fit in: 10, 25 or 100 MB, or another size typed in megabytes. */
function targetSize(recipe, { apply, refresh, redraw }) {
  const target = recipe.settings.target_size ?? 0;
  const other = !TARGETS.includes(target);
  const select = element(
    'select',
    {},
    ...TARGETS.map((bytes) => element('option', { value: bytes, textContent: formatSize(bytes) })),
    element('option', { value: 'other', textContent: t('FitOther') }),
  );
  select.value = other ? 'other' : String(target);
  select.addEventListener('change', () => {
    // Another size starts at one the list does not have, so the field to type it in shows.
    const bytes = select.value === 'other' ? 50 * MB : Number(select.value);
    apply((each) => (each.settings.target_size = bytes));
    redraw();
  });
  const parts = [field('FitTarget', select)];
  if (other) {
    const input = element('input', { type: 'number', min: 0.1, step: 0.1, value: target / MB, dir: 'ltr' });
    input.addEventListener('change', () => {
      const megabytes = Number(input.value);
      if (!(megabytes > 0)) return (input.value = target / MB);
      apply((each) => (each.settings.target_size = Math.round(megabytes * MB)));
      refresh();
    });
    parts.push(field('FitMegabytes', input));
  }
  return parts;
}

/** The controls of `step`. `refresh()` runs after each edit; `redraw()` when other controls depend on it. */
export function stepEditor(step, recipe, { apply, refresh, redraw, locked }) {
  const box = element('div', { className: 'step-editor' });
  if (step === 'save') {
    const input = element('input', { type: 'text', value: recipe.template, dir: 'ltr', spellcheck: false });
    input.addEventListener('input', () => {
      apply((each) => (each.template = input.value));
      refresh();
    });
    box.append(field('FileNameTemplate', input, 'OutputFilePathTemplateHelp'));
  } else if (step === 'fit') {
    box.append(...targetSize(recipe, { apply, refresh, redraw }));
  } else {
    const fitting = step === 'resize' && isVideo(recipe.output);
    if (fitting) box.append(sizeMode(recipe, { apply, redraw }));
    if (!(fitting && recipe.settings.video_max_height > 0)) {
      box.append(...fieldsOf(step, defaultsOf(recipe)).map((key) => control(key, recipe, { apply, refresh, redraw })));
    }
  }
  if (locked) for (const input of box.querySelectorAll('input, select')) input.disabled = true;
  return box;
}

function stepRow(step, number, recipe, options) {
  const { apply, open, toggle, redraw, locked } = options;
  const text = element('span', { className: 'step-summary', textContent: summaryText(step, recipe) });
  const head = element(
    'button',
    { type: 'button', className: 'step-head', ariaExpanded: String(open === step) },
    element('span', { className: 'step-number', textContent: number }),
    element('span', { className: 'step-text' }, element('span', { className: 'step-name', textContent: t(NAMES[step]) }), text),
  );
  head.addEventListener('click', () => toggle(step));
  const row = element('li', { className: 'step' }, head);
  row.dataset.step = step;
  if (open === step) row.classList.add('open');
  if (!locked && !FIXED.includes(step)) {
    const remove = () => {
      apply((each, defaults) => clearStep(step, each, defaults));
      if (open === step) toggle(step);
      else redraw();
    };
    row.append(iconButton('x', t('RemoveStep'), remove, { iconOnly: true, className: 'ghost step-remove' }));
  }
  if (open === step) row.append(stepEditor(step, recipe, { apply, redraw, locked, refresh: () => (text.textContent = summaryText(step, recipe)) }));
  return row;
}

function addMenu(recipe, { apply, toggle }) {
  const steps = addable(recipe, defaultsOf(recipe));
  if (!steps.length) return [];
  const choices = steps.map((step) =>
    element('button', {
      type: 'button',
      className: 'ghost',
      textContent: t(NAMES[step]),
      onclick: () => {
        apply((each, defaults) => addStep(step, each, defaults));
        toggle(step);
      },
    }),
  );
  const menu = element('div', { className: 'add-menu', hidden: true }, ...choices);
  const button = element('button', { type: 'button', className: 'add-step', ariaExpanded: 'false' }, icon('plus'), element('span', { textContent: t('AddStep') }));
  button.addEventListener('click', () => {
    menu.hidden = !menu.hidden;
    button.ariaExpanded = String(!menu.hidden);
  });
  return [button, menu];
}

/**
 * The numbered steps of `recipe` (save to is drawn by the caller) and the Add step button.
 * `open` is the step whose editor shows, `toggle(step)` opens or closes one, `redraw()` builds it all again.
 */
export function stepList(recipe, options) {
  const steps = stepsOf(recipe, defaultsOf(recipe)).filter((step) => step !== 'save');
  const list = element('ol', { className: 'steps' }, ...steps.map((step, index) => stepRow(step, index + 1, recipe, options)));
  return options.locked ? [list] : [list, ...addMenu(recipe, options)];
}
