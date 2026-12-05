// The Studio's files: what was added, the recipe each one gets, its edits and its conversion.
// The queue, stage and recipe columns draw from here and listen to `events`.

import { extensionOf, kindOf } from './formats.js';
import { t } from './i18n.js';
import { events as store, savedPresets } from './store.js';
import { latestAfter, madeResult } from './estimate-pure.js';
import { limit } from './scheduler.js';
import { defaultRecipe, groupOf, jobFile } from './studio-pure.js';
import { clampTrim } from './timecode.js';

const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;
const { open } = window.__TAURI__.dialog;
const { getCurrentWebview } = window.__TAURI__.webview;

/**
 * Every file in the queue: `{id, path, size, ext, kind, names, recipeName, recipe, edited, trim,
 * facts, thumb, job, made}`. `names` are the recipes that accept it; `recipe` is this file's own copy
 * of the chosen one, edits included; `job` is null until it is converted; `made` is what the made
 * file turned out to be, as `resultOf` gives it: null until asked, false while it is read.
 */
export const files = [];
/** Ids of the selected files. */
export const selection = new Set();
/**
 * `files` when files come or go, `select` when the selection changes, `file` (detail: id) when one
 * changes, `preview` (detail: id) when its facts or thumbnail arrive, `trim` (detail: id) when its
 * trim changes, `estimate` (detail: id) when its estimated size arrives or is dropped, `moved`
 * (detail: id) when a conversion adds a file or moves it to another group, `made` (detail: id)
 * when what its conversion made has been read.
 */
export const events = new EventTarget();

const GROUPS = ['waiting', 'converting', 'done', 'failed'];
const CHOICES_KEY = 'morvio.formatChoices';
const choices = JSON.parse(localStorage.getItem(CHOICES_KEY) ?? '{}');
let recipes = new Map();
let nextId = 1;
let anchor = null;
/** Conversions whose rows were removed: the list of jobs still names them. */
const dismissed = new Set();

const emit = (type, detail) => events.dispatchEvent(new CustomEvent(type, { detail }));
const previewSlot = limit(3);

/** Reads the file's facts and thumbnail, three files at a time; a file removed meanwhile is skipped. */
function loadPreview(file) {
  previewSlot(async () => {
    if (!files.includes(file)) return;
    file.facts = await invoke('facts', { path: file.path }).catch(() => null);
    emit('preview', file.id);
    if (!files.includes(file)) return;
    file.thumb = (await invoke('thumbnail', { path: file.path }).catch(() => '')) || null;
    emit('preview', file.id);
  });
}
const readRecipes = () => (recipes = new Map(savedPresets().map((p) => [p.name, p])));
const copyOf = (name) => (recipes.has(name) ? structuredClone(recipes.get(name)) : null);
const outputOf = (name) => recipes.get(name)?.output;
readRecipes();

/** The files in the order the queue shows them: by group, then as added. */
export const ordered = () => GROUPS.flatMap((group) => files.filter((file) => groupOf(file) === group));
export const selected = () => ordered().filter((file) => selection.has(file.id));
export const byId = (id) => files.find((file) => file.id === id);
/** Files that will convert when Convert is pressed. */
export const waiting = () => files.filter((file) => !file.job && !file.starting && file.recipe);

function newFile(path, size, names, recipeName) {
  const ext = extensionOf(path);
  return { id: nextId++, path, size, ext, kind: kindOf(ext), names, recipeName, recipe: copyOf(recipeName), edited: false, trim: null, facts: null, thumb: null, job: null, made: null };
}

/** Adds files and folders (opened recursively); a file already waiting is not added twice. */
export async function addPaths(paths) {
  if (!paths.length) return;
  invoke('keep_open');
  const present = new Set(files.filter((file) => !file.job).map((file) => file.path));
  const added = [];
  for (const info of await invoke('inspect', { paths })) {
    if (present.has(info.path)) continue;
    present.add(info.path);
    const ext = extensionOf(info.path);
    added.push(newFile(info.path, info.size, info.presets, defaultRecipe(ext, info.presets, choices, outputOf)));
  }
  files.push(...added);
  emit('files');
  added.forEach(loadPreview);
  if (added.length && !selection.size) select(added[0].id);
}

export async function pickFiles() {
  const paths = await open({ multiple: true, directory: false, title: t('AddFiles') });
  if (paths) await addPaths([paths].flat());
}

/** Removes files that are not converting. */
export function remove(ids) {
  const gone = new Set(ids.filter((id) => groupOf(byId(id) ?? {}) !== 'converting'));
  if (!gone.size) return;
  for (const id of gone) if (byId(id)?.job) dismissed.add(byId(id).job.id);
  // A copy made or being made for playing goes with the file.
  for (const id of gone) invoke('drop_playback_copy', { path: byId(id).path }).catch(() => {});
  for (let index = files.length - 1; index >= 0; index--) if (gone.has(files[index].id)) files.splice(index, 1);
  for (const id of gone) selection.delete(id);
  emit('files');
  if (!selection.size && files.length) select(ordered()[0].id);
  else emit('select');
}

/** Selects `id` alone, or adds or removes it (`extend`), or the files from the last pick to it (`range`). */
export function select(id, { extend = false, range = false } = {}) {
  const list = ordered().map((file) => file.id);
  if (range && anchor !== null && list.includes(anchor)) {
    const [from, to] = [list.indexOf(anchor), list.indexOf(id)].sort((a, b) => a - b);
    if (!extend) selection.clear();
    for (const each of list.slice(from, to + 1)) selection.add(each);
  } else if (extend) {
    if (selection.has(id) && selection.size > 1) selection.delete(id);
    else selection.add(id);
    anchor = id;
  } else {
    selection.clear();
    selection.add(id);
    anchor = id;
  }
  emit('select');
}

/** Gives the waiting files among `ids` the recipe `name`, dropping their edits. */
export function setRecipe(ids, name) {
  for (const file of ids.map(byId)) {
    if (!file || file.job || !file.names.includes(name)) continue;
    file.recipeName = name;
    file.recipe = copyOf(name);
    file.edited = false;
    choices[file.ext] = name;
    emit('file', file.id);
  }
  localStorage.setItem(CHOICES_KEY, JSON.stringify(choices));
}

/** Call after changing the `recipe` of the files `ids` in place. */
export function edited(ids) {
  for (const file of ids.map(byId)) {
    if (!file) continue;
    file.edited = true;
    emit('file', file.id);
  }
}

/** Whether `file` has a trim to show: it has a length and its recipe is not a custom command. */
export const canTrim = (file) => Boolean(file?.facts?.duration && !file.recipe?.settings.enable_ffmpeg_custom_command);

/** Converts only `start` to `end` seconds of a waiting `file`; a null `start` keeps it all. */
export function setTrim(file, start, end) {
  if (!canTrim(file) || file.job) return;
  file.trim = start === null ? null : clampTrim(start, end, file.facts.duration);
  emit('trim', file.id);
}

/** Converts every waiting file with its own recipe. */
export async function convertAll() {
  const ready = waiting();
  if (!ready.length) return;
  for (const file of ready) file.starting = true;
  emit('files');
  try {
    await invoke('convert', { files: ready.map((file) => ({ path: file.path, preset: file.recipe, trim: canTrim(file) ? file.trim : null })) });
    // Events may have arrived before the answer, or not yet: the list settles which file is which.
    for (const job of await invoke('jobs')) onJob(job);
  } finally {
    // A refused request started nothing: its files wait again.
    const stuck = ready.filter((file) => file.starting);
    for (const file of stuck) file.starting = false;
    if (stuck.length) emit('files');
  }
}

/** Reads what a finished conversion made, when it made one file. */
function readMade(file) {
  if (file.made !== null || file.job.outputs.length !== 1) return;
  file.made = false;
  invoke('facts', { path: file.job.outputs[0] }).then((facts) => {
    file.made = madeResult(facts);
    emit('made', file.id);
  }, () => {});
}

export const cancel = (file) => invoke('cancel', { id: file.job.id });

/** Takes finished files out of the queue. */
export async function clearFinished() {
  await invoke('clear_finished');
  remove(files.filter((file) => ['done', 'failed'].includes(groupOf(file))).map((file) => file.id));
}

/** A conversion changed: the file that started it shows it; a right-click job adds a file. */
function onJob(job) {
  let file = jobFile(files, job, dismissed);
  if (file === null) return;
  const isNew = !file;
  if (isNew) {
    file = newFile(job.input, job.input_size, [], job.preset);
    files.push(file);
    loadPreview(file);
  }
  if (file.job && file.job.revision > job.revision) return;
  const moved = groupOf(file) !== groupOf({ job });
  file.starting = false;
  file.job = job;
  if (job.state === 'done') readMade(file);
  // Not `files`: a batch of hundreds would redraw every column for each file.
  emit(isNew || moved ? 'moved' : 'file', file.id);
  if (isNew && !selection.size) select(file.id);
  updateCount();
}

function updateCount() {
  const active = files.filter((file) => groupOf(file) === 'converting').length;
  const count = document.getElementById('active-count');
  count.hidden = active === 0;
  count.textContent = active;
}

const estimateSoon = latestAfter(400);

/**
 * Asks for the estimated size of the one selected file, 400 ms after the selection, its recipe or
 * its trim last changed. `file.estimate` is `{bytes}` (null bytes: no guess), `{needed}` when the
 * target size is too small, or null while it is worked out; answers to older requests are dropped.
 */
function estimateLater() {
  const chosen = selected();
  const file = chosen.length === 1 ? chosen[0] : null;
  if (!file?.facts || file.job || !file.recipe) return estimateSoon();
  // The old figure is wrong from now on: it goes at once, not when the new one comes.
  file.estimate = null;
  emit('estimate', file.id);
  estimateSoon(
    () =>
      invoke('estimate', { path: file.path, preset: file.recipe, trim: canTrim(file) ? file.trim : null }).then(
        (bytes) => ({ bytes }),
        (refusal) => (refusal?.needed_bytes ? { needed: refusal.needed_bytes } : { bytes: null }),
      ),
    (answer) => {
      file.estimate = answer;
      emit('estimate', file.id);
    },
  );
}

events.addEventListener('select', estimateLater);
events.addEventListener('trim', estimateLater);
events.addEventListener('file', (event) => {
  // Progress of a converting file changes nothing; an edited recipe does.
  if (selection.has(event.detail) && !byId(event.detail)?.job) estimateLater();
});
events.addEventListener('preview', (event) => {
  const file = byId(event.detail);
  if (selection.has(event.detail) && file?.facts && file.estimate === undefined) estimateLater();
});

// After recipes are saved, waiting files that were not edited get the recipes that now apply to them.
store.addEventListener('saved', async () => {
  readRecipes();
  const plain = files.filter((file) => !file.job && !file.edited);
  if (!plain.length) return;
  const infos = new Map((await invoke('inspect', { paths: plain.map((file) => file.path) })).map((info) => [info.path, info]));
  for (const file of plain) {
    file.names = infos.get(file.path)?.presets ?? [];
    if (!file.names.includes(file.recipeName)) file.recipeName = defaultRecipe(file.ext, file.names, choices, outputOf);
    file.recipe = copyOf(file.recipeName);
  }
  emit('files');
});

document.addEventListener('keydown', (event) => {
  if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === 'o') {
    event.preventDefault();
    pickFiles();
  } else if ((event.ctrlKey || event.metaKey) && event.key === 'Enter') {
    event.preventDefault();
    convertAll();
  }
});

const overlay = document.getElementById('drop-overlay');
await getCurrentWebview().onDragDropEvent(({ payload }) => {
  overlay.hidden = !(payload.type === 'enter' || payload.type === 'over');
  if (payload.type === 'drop') {
    document.dispatchEvent(new CustomEvent('show-view', { detail: 'studio' }));
    addPaths(payload.paths);
  }
});
await listen('job', (event) => onJob(event.payload));
for (const job of await invoke('jobs')) onJob(job);
