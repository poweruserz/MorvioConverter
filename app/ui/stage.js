// The stage column: the selected file, or an invitation to add files when there are none.

import { element, icon } from './dom.js';
import { fileName } from './formats.js';
import { t } from './i18n.js';
import * as studio from './studio.js';

const column = document.getElementById('stage');

function empty() {
  return element(
    'div',
    { className: 'stage-empty' },
    element('h1', { textContent: t('DropTitle') }),
    element('p', { className: 'muted', textContent: t('DropHint') }),
    element('button', { className: 'primary', type: 'button', onclick: studio.pickFiles }, icon('plus'), element('span', { textContent: t('AddFiles') })),
  );
}

/** Redraws the column. */
export function render() {
  const chosen = studio.selected();
  if (!studio.files.length) return column.replaceChildren(empty());
  if (chosen.length !== 1) {
    return column.replaceChildren(element('div', { className: 'stage-empty' }, element('p', { className: 'muted', textContent: t('SelectedCount', chosen.length) })));
  }
  column.replaceChildren(element('header', { className: 'stage-head' }, element('h1', { textContent: fileName(chosen[0].path), title: chosen[0].path })));
}

studio.events.addEventListener('files', render);
studio.events.addEventListener('select', render);
