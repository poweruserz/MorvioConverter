// The window: switching views, the language, the save bar and the exit countdown.

import * as historyView from './history.js';
import { t, useLanguage } from './i18n.js';
import * as settingsView from './options.js';
import * as queueView from './queue.js';
import * as recipeView from './recipe.js';
import * as recipesView from './recipes.js';
import * as stageView from './stage.js';
import { data, discard, events, isDirty, save } from './store.js';

const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;

const savebar = document.getElementById('savebar');
const saveError = document.getElementById('save-error');

function showView(name) {
  for (const item of document.querySelectorAll('.nav-item')) {
    if (item.dataset.view === name) item.setAttribute('aria-current', 'page');
    else item.removeAttribute('aria-current');
  }
  for (const view of document.querySelectorAll('.view')) view.hidden = view.id !== `view-${name}`;
  if (name === 'history') historyView.render();
  // As the C# app: looking at the presets or settings keeps the app from exiting on its own.
  invoke('keep_open');
}

async function applyLanguage() {
  await useLanguage(data.settings.language);
  document.title = 'Morvio Converter';
  queueView.render();
  stageView.render();
  recipeView.render();
  recipesView.render();
  historyView.render();
  settingsView.render();
}

function toast(text) {
  const box = document.getElementById('toast');
  box.textContent = text;
  box.hidden = false;
  clearTimeout(toast.timer);
  toast.timer = setTimeout(() => (box.hidden = true), 2200);
}

async function saveChanges() {
  saveError.textContent = '';
  try {
    await save();
    toast(t('Saved'));
  } catch (message) {
    saveError.textContent = String(message);
  }
}

for (const item of document.querySelectorAll('.nav-item')) item.addEventListener('click', () => showView(item.dataset.view));
document.addEventListener('show-view', (event) => showView(event.detail));
document.addEventListener('language-changed', async () => {
  const focused = document.activeElement === document.querySelector('#view-settings select');
  await applyLanguage();
  if (focused) document.querySelector('#view-settings select')?.focus();
});
events.addEventListener('change', () => {
  savebar.hidden = !isDirty();
  if (savebar.hidden) saveError.textContent = '';
});
events.addEventListener('reset', applyLanguage);
document.getElementById('save').addEventListener('click', saveChanges);
document.getElementById('discard').addEventListener('click', discard);
document.addEventListener('keydown', (event) => {
  if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === 's' && isDirty()) {
    event.preventDefault();
    saveChanges();
  }
});

await listen('exit-countdown', ({ payload: seconds }) => {
  const banner = document.getElementById('countdown');
  banner.hidden = seconds === 0;
  banner.textContent =
    seconds > 1 ? t('ApplicationWillTerminateInMultipleSeconds', seconds) : seconds === 1 ? t('ApplicationWillTerminateInOneSecond') : '';
});
await applyLanguage();
