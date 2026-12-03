// The stage: the selected file large, its timeline (ruler, filmstrip, waveform and playhead) and
// its facts beside what the recipe makes of them. Previews of the selected file only.

import { element, icon } from './dom.js';
import { fileName } from './formats.js';
import { currentLocale, formatSize, t } from './i18n.js';
import * as studio from './studio.js';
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

// ffmpeg's codec names as people know them; others are shown in capitals.
const CODECS = { aac: 'AAC', mp3: 'MP3', mp3float: 'MP3', opus: 'Opus', vorbis: 'Vorbis', flac: 'FLAC', alac: 'ALAC', ac3: 'AC-3', eac3: 'E-AC-3', wmav2: 'WMA' };
const codecName = (codec) => (codec.startsWith('pcm_') ? 'PCM' : (CODECS[codec] ?? codec.toUpperCase()));

function channels(count) {
  if (count === 1) return t('MonoOption');
  if (count === 2) return t('StereoOption');
  return t('FactChannels', count);
}

/** The rows of the comparison: what is known about the file, as [label key, original, result]. */
function factRows(file) {
  const facts = file.facts ?? {};
  const rows = [];
  if (facts.width) rows.push(['FactPicture', `${facts.width} × ${facts.height}`]);
  if (facts.duration) rows.push(['FactDuration', formatTick(facts.duration)]);
  if (facts.pages) rows.push(['FactPages', String(facts.pages)]);
  if (facts.audio_codec) rows.push(['FactSound', `${codecName(facts.audio_codec)}, ${channels(facts.audio_channels)}`]);
  // The result's size is unknown until it is estimated or made.
  return [...rows.map(([key, value]) => [key, value, value]), ['FactSize', formatSize(file.size), '—']];
}

function compare(file) {
  const column = (titleKey, index) =>
    element(
      'div',
      { className: 'compare-side' },
      element('h3', { textContent: t(titleKey) }),
      element('dl', {}, ...factRows(file).flatMap((row) => [element('dt', { textContent: t(row[0]) }), element('dd', { textContent: row[index] })])),
    );
  return element('div', { className: 'compare' }, column('Original', 1), column('Result', 2));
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
    if (picture && view === current && current.at === at && current.parts.picture) current.parts.picture.src = picture;
  }, 150);
}

function timeline(file) {
  const playhead = element('div', { className: 'playhead' }, element('i'));
  const box = element('div', { className: 'timeline', dir: 'ltr', tabIndex: 0, role: 'slider', ariaLabel: t('Timeline'), ariaValueMin: '0', ariaValueMax: String(duration()) }, ruler(duration()));
  if (file.facts.video_codec) box.append(element('div', { className: 'strip' }));
  if (file.facts.audio_codec) box.append(element('canvas', { className: 'wave' }));
  box.append(playhead);
  const atPointer = (event) => {
    const rect = box.getBoundingClientRect();
    return ((event.clientX - rect.left) / rect.width) * duration();
  };
  box.addEventListener('pointerdown', (event) => {
    box.setPointerCapture(event.pointerId);
    seek(atPointer(event));
  });
  box.addEventListener('pointermove', (event) => {
    if (box.hasPointerCapture(event.pointerId)) seek(atPointer(event));
  });
  box.addEventListener('pointerup', sharpen);
  box.addEventListener('keydown', (event) => {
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
    }
    return;
  }
  const facts = file.facts;
  const still = !facts.duration || !facts.video_codec;
  if (still && (facts.width || facts.pages)) {
    invoke('preview', { path, at: null }).then((picture) => {
      if (view === current && picture && current.parts.picture) current.parts.picture.src = picture;
    }, () => {});
  }
  if (facts.video_codec && facts.duration) {
    invoke('filmstrip', { path }).then((strip) => {
      if (view !== current) return;
      current.strip = strip;
      fillStrip();
      showFrame();
      sharpen();
    }, () => {});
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
  view = { file, at: before?.at ?? 0, strip: before?.strip ?? null, peaks: before?.peaks ?? null, withFacts: Boolean(facts), parts: {} };
  const parts = [element('header', { className: 'stage-head' }, element('h1', { textContent: fileName(file.path), title: file.path }))];
  if (facts?.audio_codec && !facts.video_codec) {
    view.parts.bigWave = element('canvas', { className: 'wave big-wave' });
    parts.push(element('div', { className: 'preview sound' }, view.parts.bigWave));
  } else {
    const src = before?.parts.picture?.src || file.thumb || '';
    view.parts.picture = element('img', { alt: '', src, hidden: !src });
    view.parts.picture.addEventListener('load', (event) => (event.target.hidden = false));
    parts.push(element('div', { className: 'preview' }, view.parts.picture, src ? '' : element('span', { className: 'preview-badge', textContent: file.ext.toUpperCase() })));
  }
  if (timed(file)) {
    view.parts.clock = element('span', { className: 'clock' });
    parts.push(element('div', { className: 'clock-line' }, view.parts.clock, element('span', { className: 'muted', textContent: ` / ${time(facts.duration)}` })));
    parts.push(timeline(file));
  }
  if (facts) parts.push(compare(file));
  column.replaceChildren(...parts);
  if (view.parts.timeline) seek(view.at);
  fillStrip();
  fillWave();
  load(view);
}

studio.events.addEventListener('files', render);
studio.events.addEventListener('select', render);
studio.events.addEventListener('preview', (event) => {
  if (view?.file.id !== event.detail) return;
  // The facts decide what the stage shows; the thumbnail only stands in until a sharp picture comes.
  if (!view.withFacts && view.file.facts) return render();
  const picture = view.parts.picture;
  if (picture && !picture.getAttribute('src') && view.file.thumb) picture.src = view.file.thumb;
});
