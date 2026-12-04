// The stage: the selected file large, its timeline (ruler, filmstrip, waveform and playhead) and
// its facts beside what the recipe makes of them. Previews of the selected file only.

import { element, icon } from './dom.js';
import { codecName, pictureText, resultOf } from './estimate-pure.js';
import { extensionOf, fileName, kindOf } from './formats.js';
import { currentLocale, formatSize, list, t } from './i18n.js';
import * as studio from './studio.js';
import { shownPicture } from './studio-pure.js';
import { formatTick, formatTime, tickStep } from './timecode.js';

const { invoke } = window.__TAURI__.core;
const column = document.getElementById('stage');

/** The file on the stage and what belongs to it: the playhead, frames, peaks and elements. */
let view = null;

function empty() {
  return element(
    'div',
    { className: 'stage-empty' },
    element('h1', { textContent: t('DropTitle') }),
    element('p', { className: 'muted', textContent: t('DropHint') }),
    element('button', { className: 'primary', type: 'button', onclick: studio.pickFiles }, icon('plus'), element('span', { textContent: t('AddFiles') })),
  );
}

const duration = () => view.file.facts?.duration ?? 0;
const timed = (file) => Boolean(file.facts?.duration && (file.facts.video_codec || file.facts.audio_codec));
const time = (seconds) => formatTime(seconds, currentLocale());

function channels(count) {
  if (count === 1) return t('MonoOption');
  if (count === 2) return t('StereoOption');
  return t('FactChannels', count);
}

const soundText = (codec, count) => (count ? list([codec, channels(count)]) : codec);

/** The output's size once made, else the estimate. */
function resultSize(file) {
  if (file.job?.state === 'done') return formatSize(file.job.output_size);
  return file.estimate?.bytes ? `≈ ${formatSize(file.estimate.bytes)}` : '—';
}

/** The rows of the comparison: what is known about the file and what the recipe makes, or made, of it. */
function factRows(file) {
  const facts = file.facts ?? {};
  const result = file.made || (file.recipe ? resultOf(facts, file.recipe, studio.canTrim(file) ? file.trim : null) : null);
  const rows = [];
  if (facts.width) rows.push(['FactPicture', pictureText(facts.width, facts.height), result && pictureText(result.width, result.height)]);
  if (facts.duration) rows.push(['FactDuration', formatTick(facts.duration), result && (result.duration ? formatTick(result.duration) : '—')]);
  if (facts.pages) rows.push(['FactPages', String(facts.pages), String(facts.pages)]);
  if (facts.audio_codec) {
    const sound = result?.sound;
    rows.push(['FactSound', soundText(codecName(facts.audio_codec), facts.audio_channels), result && (sound ? soundText(sound.codec, sound.channels) : '—')]);
  }
  return [...rows.map(([key, value, made]) => [key, value, made ?? value, made !== null && made !== value && made !== '—']), ['FactSize', formatSize(file.size), resultSize(file), false]];
}

function compare(file) {
  const column = (titleKey, index) =>
    element(
      'div',
      { className: 'compare-side' },
      element('h3', { textContent: t(titleKey) }),
      element(
        'dl',
        {},
        ...factRows(file).flatMap((row) => [element('dt', { textContent: t(row[0]) }), element('dd', { textContent: row[index], className: index === 2 && row[3] ? 'changed' : '' })]),
      ),
    );
  return element('div', { className: 'compare' }, column('Original', 1), column('Result', 2));
}

function updateCompare() {
  const table = compare(view.file);
  view.parts.compare?.replaceWith(table);
  view.parts.compare = table;
}

/** The made file, when it has a picture to show: a video's first frame or the image. */
function madePicture(file) {
  if (file.job?.state !== 'done' || file.job.outputs.length !== 1) return null;
  const output = file.job.outputs[0];
  return ['video', 'image'].includes(kindOf(extensionOf(output))) ? output : null;
}

/** Original and Result buttons over the preview of a converted file. */
function pictureToggle(output) {
  const show = async (which) => {
    view.showing = which;
    for (const button of buttons) button.ariaPressed = String(button.dataset.which === which);
    const current = view;
    const { path, at } = shownPicture(which, output, current.file.path, current.parts.timeline ? current.at : null);
    const picture = await invoke('preview', { path, at }).catch(() => '');
    if (picture && view === current && current.showing === which) current.parts.picture.src = picture;
  };
  const buttons = ['original', 'result'].map((which) => {
    const button = element('button', { type: 'button', textContent: t(which === 'result' ? 'Result' : 'Original'), ariaPressed: String(which === 'original') });
    button.dataset.which = which;
    button.addEventListener('click', () => show(which));
    return button;
  });
  return element('div', { className: 'picture-toggle', role: 'group' }, ...buttons);
}

function ruler(length) {
  const step = tickStep(length);
  const marks = [];
  for (let at = 0; at < length + 0.001; at += step) {
    const mark = element('span', { textContent: formatTick(at) });
    mark.style.left = `${(at / length) * 100}%`;
    // A mark at the right edge ends there instead of running past it.
    if (at / length > 0.96) mark.classList.add('last');
    marks.push(mark);
  }
  return element('div', { className: 'ruler', ariaHidden: 'true' }, ...marks);
}

/** Draws the peaks as bars mirrored around the middle, at the canvas's size on screen. */
function drawWave(canvas, peaks) {
  const scale = window.devicePixelRatio || 1;
  const width = Math.round(canvas.clientWidth * scale);
  const height = Math.round(canvas.clientHeight * scale);
  if (!width || !height) return;
  canvas.width = width;
  canvas.height = height;
  const context = canvas.getContext('2d');
  context.clearRect(0, 0, width, height);
  if (!peaks.length) return;
  context.fillStyle = getComputedStyle(canvas).color;
  // Scaled to the loudest peak, so a quiet recording still shows its shape.
  const loudest = Math.max(...peaks, 0.01);
  const bar = Math.max(1, Math.round(2 * scale));
  for (let x = 0; x < width; x += bar + 1) {
    const peak = peaks[Math.min(peaks.length - 1, Math.floor((x / width) * peaks.length))];
    const h = Math.max(scale, (peak / loudest) * (height - 2));
    context.fillRect(x, (height - h) / 2, bar, h);
  }
}

const waveSizes = new ResizeObserver((entries) => {
  for (const entry of entries) if (view?.peaks) drawWave(entry.target, view.peaks);
});

function showFrame() {
  const strip = view.strip;
  if (!strip?.length || !view.parts.picture) return;
  const index = Math.min(strip.length - 1, Math.floor((view.at / Math.max(duration(), 0.001)) * strip.length));
  view.parts.picture.src = strip[index];
}

function seek(at) {
  view.at = Math.min(duration(), Math.max(0, at));
  if (view.showing === 'result') {
    // Moving through the timeline shows the original again.
    view.showing = 'original';
    for (const button of column.querySelectorAll('.picture-toggle button')) button.ariaPressed = String(button.dataset.which === 'original');
  }
  const { playhead, timeline, clock } = view.parts;
  const share = `${(view.at / Math.max(duration(), 0.001)) * 100}%`;
  playhead.style.left = share;
  timeline.ariaValueNow = String(view.at);
  timeline.ariaValueText = time(view.at);
  clock.textContent = time(view.at);
  showFrame();
}

/** Asks for a sharp picture of the frame under the playhead once it stops moving. */
function sharpen() {
  clearTimeout(sharpen.timer);
  const current = view;
  sharpen.timer = setTimeout(async () => {
    const at = current.at;
    const picture = await invoke('preview', { path: current.file.path, at }).catch(() => '');
    if (picture && view === current && current.at === at && current.parts.picture) {
      current.parts.picture.src = picture;
      current.sharp = true;
    }
  }, 150);
}

/**
 * Calls `move` with each pointer move from a press on `target` until it is let go. The pointer is
 * captured so the drag goes on outside the element, but a failed capture does not stop it.
 */
function onDrag(target, move, end) {
  let dragging = false;
  target.addEventListener('pointerdown', (event) => {
    // A press on a handle is not one on the timeline under it.
    event.stopPropagation();
    dragging = true;
    target.setPointerCapture(event.pointerId);
    move(event);
  });
  target.addEventListener('pointermove', (event) => dragging && move(event));
  const stop = () => {
    if (!dragging) return;
    dragging = false;
    end();
  };
  target.addEventListener('pointerup', stop);
  target.addEventListener('pointercancel', stop);
}

/** The seconds under the pointer on the timeline. */
function atPointer(event) {
  const rect = view.parts.timeline.getBoundingClientRect();
  return ((event.clientX - rect.left) / rect.width) * duration();
}

/** The kept part of the file on the stage, in seconds: its trim, or all of it. */
function bounds() {
  const trim = view.file.trim;
  return trim ? [trim.start, trim.start + trim.length] : [0, duration()];
}

/** The trim over the tracks: the parts cut off shaded, and a handle at each end to drag. */
function trimLayer(file) {
  const before = element('div', { className: 'shade' });
  const after = element('div', { className: 'shade after' });
  const range = element('div', { className: 'range' });
  const handles = ['in', 'out'].map((side) => element('div', { className: `handle ${side}`, title: t('TrimHandle') }));
  handles.forEach((handle, index) => {
    const move = (event) => {
      const [start, end] = bounds();
      const at = atPointer(event);
      if (index === 0) studio.setTrim(file, Math.min(at, end - 0.1), end);
      else studio.setTrim(file, start, Math.max(at, start + 0.1));
      // The picture shows the frame the cut is at.
      seek(bounds()[index]);
    };
    onDrag(handle, (event) => event.type === 'pointermove' && move(event), sharpen);
  });
  view.parts.trim = { before, after, range, handles };
  return element('div', { className: 'trim-layer' }, before, range, after, ...handles);
}

function showTrim() {
  const parts = view.parts.trim;
  if (!parts) return;
  const [start, end] = bounds();
  const share = (seconds) => `${(seconds / Math.max(duration(), 0.001)) * 100}%`;
  parts.before.style.width = share(start);
  parts.after.style.left = share(end);
  parts.range.style.left = share(start);
  parts.range.style.width = share(end - start);
  parts.range.hidden = !view.file.trim;
  parts.handles[0].style.left = share(start);
  parts.handles[1].style.left = share(end);
  for (const handle of parts.handles) handle.hidden = Boolean(view.file.job);
}

function timeline(file) {
  const playhead = element('div', { className: 'playhead' }, element('i'));
  const tracks = element('div', { className: 'tracks' });
  if (file.facts.video_codec) tracks.append(element('div', { className: 'strip' }));
  if (file.facts.audio_codec) tracks.append(element('canvas', { className: 'wave' }));
  if (studio.canTrim(file)) tracks.append(trimLayer(file));
  const box = element('div', { className: 'timeline', dir: 'ltr', tabIndex: 0, role: 'slider', ariaLabel: t('Timeline'), ariaValueMin: '0', ariaValueMax: String(duration()) }, ruler(duration()), tracks, playhead);
  onDrag(box, (event) => seek(atPointer(event)), sharpen);
  box.addEventListener('keydown', (event) => {
    if (!event.ctrlKey && !event.metaKey && !event.altKey) {
      // I and O set the trim's start and end at the playhead (ı and İ on a Turkish keyboard).
      const [start, end] = bounds();
      if (/^[iıIİ]$/.test(event.key)) return studio.setTrim(file, view.at, end);
      if (/^[oO]$/.test(event.key)) return studio.setTrim(file, start, view.at);
    }
    const step = event.shiftKey ? 10 : 1;
    const to = { ArrowLeft: view.at - step, ArrowRight: view.at + step, Home: 0, End: duration() }[event.key];
    if (to === undefined) return;
    event.preventDefault();
    seek(to);
    sharpen();
  });
  view.parts.playhead = playhead;
  view.parts.timeline = box;
  return box;
}

function fillStrip() {
  const strip = view.parts.timeline?.querySelector('.strip');
  if (strip && view.strip) strip.replaceChildren(...view.strip.map((src) => element('img', { src, alt: '', draggable: false })));
}

function fillWave() {
  if (!view.peaks) return;
  for (const canvas of [view.parts.timeline?.querySelector('.wave'), view.parts.bigWave]) {
    if (!canvas) continue;
    drawWave(canvas, view.peaks);
    waveSizes.observe(canvas);
  }
}

/** The file's type instead of the spinner, when no picture of it is coming. */
function noPicture(current) {
  const wait = current.parts.wait;
  if (view !== current || !wait || current.parts.picture?.getAttribute('src')) return;
  wait.className = 'preview-badge';
  wait.textContent = current.file.ext.toUpperCase();
}

/** Starts the previews of the file on the stage; answers for a file no longer shown are dropped. */
async function load(current) {
  const { file } = current;
  const path = file.path;
  if (!file.facts) {
    // The queue reads the facts too; whichever answer comes first draws the stage again.
    const facts = await invoke('facts', { path }).catch(() => null);
    if (view === current && facts && !file.facts) {
      file.facts = facts;
      render();
    } else if (!facts) {
      noPicture(current);
    }
    return;
  }
  const facts = file.facts;
  const still = !facts.duration || !facts.video_codec;
  if (still && (facts.width || facts.pages)) {
    invoke('preview', { path, at: null }).catch(() => '').then((picture) => {
      if (view === current && picture && current.parts.picture) current.parts.picture.src = picture;
      else noPicture(current);
    });
  }
  if (facts.video_codec && facts.duration) {
    // The frame under the playhead first: the filmstrip's ffmpeg runs would hold it up.
    const at = current.at;
    invoke('preview', { path, at }).catch(() => '').then((picture) => {
      if (view !== current) return;
      if (picture && current.at === at) {
        current.parts.picture.src = picture;
        current.sharp = true;
      }
      invoke('filmstrip', { path }).then((strip) => {
        if (view !== current) return;
        current.strip = strip;
        fillStrip();
        // Its small frames stand in only when the sharp one did not come.
        if (!current.sharp) showFrame();
        if (!strip.length) noPicture(current);
      }, () => noPicture(current));
    });
  }
  if (facts.audio_codec) {
    invoke('waveform', { path }).then((peaks) => {
      if (view !== current) return;
      current.peaks = peaks;
      fillWave();
    }, () => {});
  }
}

/** Redraws the column. */
export function render() {
  waveSizes.disconnect();
  const chosen = studio.selected();
  if (!studio.files.length) {
    view = null;
    return column.replaceChildren(empty());
  }
  if (chosen.length !== 1) {
    view = null;
    return column.replaceChildren(element('div', { className: 'stage-empty' }, element('p', { className: 'muted', textContent: t('SelectedCount', chosen.length) })));
  }
  const file = chosen[0];
  const before = view?.file === file ? view : null;
  const facts = file.facts;
  view = { file, at: before?.at ?? 0, strip: before?.strip ?? null, peaks: before?.peaks ?? null, withFacts: Boolean(facts), showing: 'original', parts: {} };
  const parts = [element('header', { className: 'stage-head' }, element('h1', { textContent: fileName(file.path), title: file.path }))];
  if (facts?.audio_codec && !facts.video_codec) {
    view.parts.bigWave = element('canvas', { className: 'wave big-wave' });
    parts.push(element('div', { className: 'preview sound' }, view.parts.bigWave));
  } else {
    // The attribute, not the property: an empty src reads back as the page's own address.
    const src = before?.parts.picture?.getAttribute('src') || file.thumb || '';
    view.parts.picture = element('img', { alt: '', src, hidden: !src });
    view.parts.picture.addEventListener('load', (event) => (event.target.hidden = false));
    // What load() asks a picture for: a timed video, else anything with a size or pages.
    const coming = !facts || (facts.video_codec && facts.duration) || facts.width || facts.pages;
    view.parts.wait = element('span', { className: coming ? 'spinner' : 'preview-badge', ariaHidden: 'true', textContent: coming ? '' : file.ext.toUpperCase() });
    const preview = element('div', { className: 'preview' }, view.parts.picture, src ? '' : view.parts.wait);
    const made = madePicture(file);
    if (made) preview.append(pictureToggle(made));
    parts.push(preview);
  }
  if (timed(file)) {
    view.parts.clock = element('span', { className: 'clock' });
    parts.push(element('div', { className: 'clock-line' }, view.parts.clock, element('span', { className: 'muted', textContent: ` / ${time(facts.duration)}` })));
    parts.push(timeline(file));
  }
  if (facts) {
    view.parts.compare = compare(file);
    parts.push(view.parts.compare);
  }
  column.replaceChildren(...parts);
  if (view.parts.timeline) seek(view.at);
  showTrim();
  fillStrip();
  fillWave();
  load(view);
}

studio.events.addEventListener('files', render);
studio.events.addEventListener('select', render);
studio.events.addEventListener('trim', (event) => {
  if (view?.file.id !== event.detail) return;
  showTrim();
  updateCompare();
});
studio.events.addEventListener('estimate', (event) => {
  if (view?.file.id === event.detail) updateCompare();
});
// An edited recipe changes the Result; progress of a conversion changes nothing here.
studio.events.addEventListener('file', (event) => view?.file.id === event.detail && !view.file.job && updateCompare());
// What the made file turned out to be replaces the prediction.
studio.events.addEventListener('made', (event) => view?.file.id === event.detail && updateCompare());
// Starting locks the trim; finishing brings the made size and the Result picture.
studio.events.addEventListener('moved', (event) => view?.file.id === event.detail && render());
studio.events.addEventListener('preview', (event) => {
  if (view?.file.id !== event.detail) return;
  // The facts decide what the stage shows; the thumbnail only stands in until a sharp picture comes.
  if (!view.withFacts && view.file.facts) return render();
  const picture = view.parts.picture;
  if (picture && !picture.getAttribute('src') && view.file.thumb) picture.src = view.file.thumb;
});
