// The stage: the selected file large, its timeline (ruler, filmstrip, waveform and playhead) and
// its facts beside what the recipe makes of them. Previews of the selected file only.

import { element, icon, iconButton } from './dom.js';
import { codecName, pictureText, resultOf } from './estimate-pure.js';
import { extensionOf, fileName, kindOf } from './formats.js';
import { currentLocale, formatSize, list, t } from './i18n.js';
import { SPEEDS, frameStep, nextSpeed, ownsKey, playFrom, playsNatively } from './player-pure.js';
import { applySession, copyOf, mediaFor, session } from './player.js';
import * as studio from './studio.js';
import { shownPicture } from './studio-pure.js';
import { formatTick, formatTime, tickStep } from './timecode.js';

const { invoke } = window.__TAURI__.core;
const column = document.getElementById('stage');
// Asked which codecs the window's player can play.
const probe = document.createElement('video');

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
    const current = view;
    if (which === 'result') enterResult(current, output);
    else leaveResult(current);
    // A player shows its own frame.
    if (which === 'original' ? current.media : current.resultMedia) return;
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

/** Moves the playhead and the clock to `view.at`. */
function place() {
  const { playhead, timeline } = view.parts;
  if (!playhead) return;
  playhead.style.left = `${(view.at / Math.max(duration(), 0.001)) * 100}%`;
  timeline.ariaValueNow = String(view.at);
  timeline.ariaValueText = time(view.at);
  showClock();
}

/** The clock of what is shown: the made file's own time and length while Result is shown. */
function showClock() {
  const { clock, total } = view.parts;
  if (!clock) return;
  const result = view.showing === 'result' ? view.file.result : null;
  clock.textContent = time(result ? (view.resultMedia?.currentTime ?? 0) : view.at);
  total.textContent = ` / ${time(result ? (result.facts?.duration ?? 0) : duration())}`;
}

/** Moves to `at` while dragging or stepping: filmstrip frames stand in until a sharp one comes. */
function seek(at) {
  view.at = Math.min(duration(), Math.max(0, at));
  // Moving through the timeline shows the original again.
  if (view.showing === 'result') leaveResult(view);
  const media = view.media;
  if (media) {
    // Playing goes on once the drag is let go and the picture is there.
    if (!media.paused) {
      view.resume = true;
      media.pause();
    }
    view.parts.preview?.classList.add('scrubbing');
  }
  place();
  showFrame();
}

/** Asks for a sharp picture of the frame under the playhead once it stops moving. */
function sharpen() {
  clearTimeout(sharpen.timer);
  const current = view;
  // The window's player shows the exact frame itself.
  if (current.media) {
    current.media.currentTime = current.at;
    return;
  }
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
    const strip = () =>
      invoke('filmstrip', { path }).then((strip) => {
        if (view !== current) return;
        current.strip = strip;
        fillStrip();
        // Its small frames stand in only when the sharp one did not come.
        if (!current.sharp) showFrame();
        if (!strip.length) noPicture(current);
      }, () => noPicture(current));
    // A file the window plays shows its frames itself.
    if (current.native) strip();
    else {
      // The frame under the playhead first: the filmstrip's ffmpeg runs would hold it up.
      const at = current.at;
      invoke('preview', { path, at }).catch(() => '').then((picture) => {
        if (view !== current) return;
        if (picture && current.at === at) {
          current.parts.picture.src = picture;
          current.sharp = true;
        }
        strip();
      });
    }
  }
  if (facts.audio_codec) {
    invoke('waveform', { path }).then((peaks) => {
      if (view !== current) return;
      current.peaks = peaks;
      fillWave();
    }, () => {});
  }
}

/* Playing */

/** The view showing `media`, while it is still on the stage. */
const showing = (media) => (view?.media === media ? view : null);

/** The window's player shows the frame: the stand-in picture gives way, and playing goes on. */
function shown(media) {
  const current = showing(media);
  if (!current) return;
  current.parts.preview?.classList.remove('scrubbing');
  if (current.showing === 'original') current.parts.preview?.classList.add('media-ready');
  if (current.resume) {
    current.resume = false;
    media.play().catch(() => {});
  }
}

/** Moves the playhead and the clock with the playing time, a frame at a time. */
function follow(media) {
  const step = () => {
    const current = showing(media);
    if (!current || media.paused || current.resume) return;
    current.at = Math.min(media.currentTime, duration());
    place();
    requestAnimationFrame(step);
  };
  requestAnimationFrame(step);
}

function showPlaying() {
  const button = view?.parts.play;
  if (!button) return;
  const media = active();
  const playing = Boolean(media && !media.paused);
  button.replaceChildren(icon(playing ? 'pause' : 'play'));
  button.title = button.ariaLabel = t(playing ? 'Pause' : 'Play');
}

/** The copy's progress over the preview while ▶ waits for it, or why nothing plays. */
function showNote() {
  const preview = view?.parts.preview;
  if (!preview) return;
  const { copy, cannotPlay, wantsPlay } = (view.showing === 'result' ? view.file.result : view.file) ?? {};
  const waiting = copy?.making && wantsPlay && !active();
  const text = cannotPlay ? t('PlaybackFailed') : waiting ? t('PreparingPlayback', Math.round(copy.fraction * 100)) : '';
  if (!text) {
    view.parts.note?.remove();
    view.parts.note = null;
    return;
  }
  if (!view.parts.note) {
    view.parts.note = element('div', { className: 'playback-note', role: 'status' }, element('span', { className: 'spinner' }), element('span'));
    preview.append(view.parts.note);
  }
  view.parts.note.classList.toggle('failed', Boolean(cannotPlay));
  view.parts.note.lastChild.textContent = text;
}

/** Puts `media` on the stage for the file shown, and follows what it does. */
function attach(media) {
  const current = view;
  const file = current.file;
  current.media = media;
  media.hidden = current.showing === 'result';
  if (media.tagName === 'VIDEO') current.parts.preview.prepend(media);
  media.addEventListener('loadeddata', () => {
    const current = showing(media);
    if (!current) return;
    if (Math.abs(media.currentTime - current.at) > 0.05) media.currentTime = current.at;
    else shown(media);
  });
  media.addEventListener('seeked', () => shown(media));
  media.addEventListener('play', () => {
    showPlaying();
    follow(media);
  });
  media.addEventListener('pause', () => {
    const current = showing(media);
    if (!current) return;
    showPlaying();
    // A pause for a drag keeps the dragged time.
    if (!current.resume) {
      current.at = Math.min(media.currentTime, duration());
      place();
    }
  });
  media.addEventListener('ended', () => {
    const current = showing(media);
    if (!current) return;
    current.at = duration();
    place();
    showPlaying();
  });
  media.addEventListener('error', () => {
    const current = showing(media);
    if (!current) return;
    // The window could not play it after all: a copy plays instead, once, and ffmpeg shows the frame.
    const copyFailed = !current.native;
    current.media = null;
    current.native = false;
    file.needsCopy = true;
    drop(media);
    current.parts.preview?.classList.remove('media-ready', 'scrubbing');
    showPlaying();
    sharpen();
    if (copyFailed) {
      file.cannotPlay = true;
      showNote();
    } else if (file.wantsPlay) {
      playFromCopy(file);
    }
  });
  if (current.at > 0) media.currentTime = current.at;
  showPlaying();
}

/** Stops `media` reading its file. */
function drop(media) {
  media.pause();
  media.removeAttribute('src');
  media.load();
  media.remove();
}

/** Gives the file on the stage the window's own player. */
function attachNative() {
  const { file } = view;
  mediaFor(file.path, Boolean(file.facts.video_codec)).then(
    (media) => {
      if (view?.file === file && view.native && !view.media) return attach(media);
      // Asked twice by quick redraws: the spare one stops reading the file.
      drop(media);
    },
    () => {
      file.needsCopy = true;
      if (view?.file !== file) return;
      view.native = false;
      sharpen();
    },
  );
}

/** Plays `file` from a copy, made first when there is none yet. */
async function playFromCopy(file) {
  const copy = copyOf(file, () => view?.file === file && showNote());
  showNote();
  const media = await copy.promise.then((path) => mediaFor(path, Boolean(file.facts.video_codec))).catch(() => null);
  if (view?.file !== file) return media && drop(media);
  if (!media) {
    file.cannotPlay = true;
    return showNote();
  }
  if (view.media || !file.wantsPlay) {
    drop(media);
    return showNote();
  }
  view.resume = true;
  attach(media);
  showNote();
}

/** ▶ and ⏸: plays from the playhead, or from the start at the end. */
function togglePlay() {
  const current = view;
  if (!current?.parts.play) return;
  if (current.showing === 'result') return toggleResult(current);
  const { file, media } = current;
  if (media && !media.paused) return media.pause();
  if (!media && file.copy?.making && file.wantsPlay) {
    // ⏸ while the copy is made: it is not played once ready.
    file.wantsPlay = false;
    return showNote();
  }
  file.wantsPlay = true;
  const from = playFrom(current.at, duration());
  if (from !== current.at) {
    current.at = from;
    place();
  }
  if (!media) return current.native ? undefined : playFromCopy(file);
  if (Math.abs(media.currentTime - from) > 0.05) {
    current.resume = true;
    media.currentTime = from;
  } else {
    media.play().catch(() => {});
  }
}

/** One frame back (-1) or on (1); a playing file pauses. */
function stepFrame(step) {
  if (view.showing === 'result') {
    const media = view.resultMedia;
    if (!media) return;
    media.pause();
    media.currentTime = frameStep(media.currentTime, view.file.result.facts?.fps, step, media.duration || 0);
    return;
  }
  const media = view.media;
  const at = (from) => frameStep(from, view.file.facts.fps, step, duration());
  if (!media) {
    seek(at(view.at));
    return sharpen();
  }
  if (!media.paused) {
    media.pause();
    view.at = media.currentTime;
  }
  view.at = at(view.at);
  place();
  media.currentTime = view.at;
}

function setSpeed(speed) {
  session.speed = speed;
  for (const media of [view?.media, view?.resultMedia]) if (media) applySession(media);
  if (view?.parts.speed) view.parts.speed.value = String(speed);
}

function setSound(volume, muted) {
  Object.assign(session, { volume, muted });
  for (const media of [view?.media, view?.resultMedia]) if (media) applySession(media);
  const { mute, volume: slider } = view?.parts ?? {};
  if (mute) {
    mute.replaceChildren(icon(muted ? 'mute' : 'sound'));
    mute.title = mute.ariaLabel = t(muted ? 'Unmute' : 'Mute');
  }
  if (slider) slider.value = String(volume);
}

/** ⏮ ▶ ⏭, the clock, the speed and the sound. */
function controls() {
  const ghost = { iconOnly: true, className: 'ghost' };
  const play = iconButton('play', t('Play'), togglePlay, ghost);
  const back = iconButton('frame-back', t('PreviousFrame'), () => stepFrame(-1), ghost);
  const forward = iconButton('frame-forward', t('NextFrame'), () => stepFrame(1), ghost);
  const number = new Intl.NumberFormat(currentLocale());
  const speed = element('select', { className: 'speed', title: t('PlaybackSpeed'), ariaLabel: t('PlaybackSpeed') }, ...SPEEDS.map((value) => element('option', { value: String(value), textContent: `${number.format(value)}×` })));
  speed.value = String(session.speed);
  speed.addEventListener('change', () => setSpeed(Number(speed.value)));
  const mute = iconButton('sound', t('Mute'), () => setSound(session.volume, !session.muted), ghost);
  const volume = element('input', { type: 'range', className: 'volume', min: '0', max: '1', step: '0.05', title: t('Volume'), ariaLabel: t('Volume') });
  volume.addEventListener('input', () => setSound(Number(volume.value), false));
  view.parts.clock = element('span', { className: 'clock' });
  Object.assign(view.parts, { play, speed, mute, volume });
  view.parts.total = element('span', { className: 'muted' });
  const clock = element('span', { className: 'clock-line' }, view.parts.clock, view.parts.total);
  return element('div', { className: 'player-line' }, back, play, forward, clock, element('span', { className: 'grow' }), speed, mute, volume);
}

/* Playing the Result: the made file has its own player and clock; the timeline stays the source's. */

/** The player of what is shown. */
const active = () => (view?.showing === 'result' ? view.resultMedia : view?.media);

function markShowing(current) {
  for (const button of current.parts.preview?.querySelectorAll('.picture-toggle button') ?? []) button.ariaPressed = String(button.dataset.which === current.showing);
}

/** Shows the made file at `output`: the source pauses and the clock gives the made file's time. */
function enterResult(current, output) {
  const file = current.file;
  current.showing = 'result';
  file.wantsPlay = false;
  markShowing(current);
  if (file.result?.path !== output) file.result = { path: output };
  if (current.media) {
    current.media.pause();
    current.media.hidden = true;
  }
  const result = current.resultMedia;
  if (result) result.hidden = false;
  current.parts.preview?.classList.toggle('media-ready', Boolean(result && result.readyState >= 2));
  current.parts.preview?.classList.remove('scrubbing');
  if (!file.result.facts) {
    invoke('facts', { path: output }).then((facts) => {
      file.result.facts = facts;
      if (view?.file === file) showClock();
    }, () => {});
  }
  showPlaying();
  showClock();
  showNote();
}

/** Goes back to the source from the Result. */
function leaveResult(current) {
  current.showing = 'original';
  markShowing(current);
  if (current.resultMedia) {
    current.resultMedia.pause();
    current.resultMedia.hidden = true;
  }
  if (current.media) current.media.hidden = false;
  current.parts.preview?.classList.toggle('media-ready', Boolean(current.media && current.media.readyState >= 2));
  showPlaying();
  showClock();
  showNote();
}

/** Puts the made file's player on the stage; it plays once it can. */
function attachResult(media) {
  const current = view;
  const result = current.file.result;
  const live = () => (view?.resultMedia === media ? view : null);
  current.resultMedia = media;
  media.hidden = current.showing !== 'result';
  current.parts.preview.prepend(media);
  media.addEventListener('loadeddata', () => {
    const current = live();
    if (!current || current.showing !== 'result') return;
    current.parts.preview.classList.add('media-ready');
    media.play().catch(() => {});
  });
  media.addEventListener('play', () => {
    showPlaying();
    const tick = () => {
      if (!live() || media.paused) return;
      showClock();
      requestAnimationFrame(tick);
    };
    requestAnimationFrame(tick);
  });
  for (const type of ['pause', 'ended', 'seeked']) {
    media.addEventListener(type, () => {
      if (!live()) return;
      showPlaying();
      showClock();
    });
  }
  media.addEventListener('error', () => {
    if (!live()) return;
    result.cannotPlay = true;
    showNote();
  });
}

/** ▶ and ⏸ while Result is shown: the made file plays from its start, natively or from a copy. */
async function toggleResult(current) {
  const media = current.resultMedia;
  if (media) {
    if (!media.paused) return media.pause();
    if (media.ended) media.currentTime = 0;
    return media.play().catch(() => {});
  }
  const file = current.file;
  const result = file.result;
  if (result.copy?.making && result.wantsPlay) {
    result.wantsPlay = false;
    return showNote();
  }
  result.facts ??= await invoke('facts', { path: result.path }).catch(() => null);
  const facts = result.facts;
  // A made picture, such as a PNG, has nothing to play.
  if (!facts?.duration || !facts.video_codec) return;
  result.wantsPlay = true;
  const ready = playsNatively(extensionOf(result.path), facts, (type) => probe.canPlayType(type))
    ? Promise.resolve(result.path)
    : copyOf(result, () => view?.file === file && showNote()).promise;
  showNote();
  const player = await ready.then((path) => mediaFor(path, true)).catch(() => null);
  const still = view?.file === file && view.showing === 'result' && !view.resultMedia && result.wantsPlay;
  if (!still) {
    if (player) drop(player);
  } else if (!player) {
    result.cannotPlay = true;
  } else {
    attachResult(player);
  }
  showNote();
}

/** A redraw shows the Original: the Result's player stops. */
function releaseResult(old) {
  if (old.file.result) old.file.result.wantsPlay = false;
  if (old.resultMedia) drop(old.resultMedia);
  old.resultMedia = null;
}

/** Lets go of the player of a file leaving the stage, so nothing plays on unseen. */
function release(old) {
  old.file.wantsPlay = false;
  releaseResult(old);
  const media = old.media;
  if (!media) return;
  old.media = null;
  drop(media);
}

/** Redraws the column. */
export function render() {
  waveSizes.disconnect();
  const chosen = studio.selected();
  if (view && !(chosen.length === 1 && chosen[0] === view.file)) release(view);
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
  if (before) releaseResult(before);
  const facts = file.facts;
  const native = timed(file) && !file.needsCopy && playsNatively(file.ext, facts, (type) => probe.canPlayType(type));
  view = { file, at: before?.at ?? 0, strip: before?.strip ?? null, peaks: before?.peaks ?? null, withFacts: Boolean(facts), showing: 'original', native, media: before?.media ?? null, resume: false, parts: {} };
  const parts = [element('header', { className: 'stage-head' }, element('h1', { textContent: fileName(file.path), title: file.path }))];
  if (facts?.audio_codec && !facts.video_codec) {
    view.parts.bigWave = element('canvas', { className: 'wave big-wave' });
    view.parts.preview = element('div', { className: 'preview sound', tabIndex: -1 }, view.parts.bigWave);
    parts.push(view.parts.preview);
  } else {
    // The attribute, not the property: an empty src reads back as the page's own address.
    const src = before?.parts.picture?.getAttribute('src') || file.thumb || '';
    view.parts.picture = element('img', { alt: '', src, hidden: !src });
    view.parts.picture.addEventListener('load', (event) => (event.target.hidden = false));
    // What load() asks a picture for: a timed video, else anything with a size or pages.
    const coming = !facts || (facts.video_codec && facts.duration) || facts.width || facts.pages;
    view.parts.wait = element('span', { className: coming ? 'spinner' : 'preview-badge', ariaHidden: 'true', textContent: coming ? '' : file.ext.toUpperCase() });
    // Focusable, so the player's keys work once the picture is clicked.
    const preview = element('div', { className: 'preview', tabIndex: -1 }, view.parts.picture, src ? '' : view.parts.wait);
    view.parts.preview = preview;
    if (view.media?.tagName === 'VIDEO') {
      // Moved within this task, so it goes on playing.
      // A redraw shows the Original, so a video hidden behind the Result shows again.
      view.media.hidden = false;
      preview.prepend(view.media);
      if (view.media.readyState >= 2) preview.classList.add('media-ready');
    }
    const made = madePicture(file);
    if (made) preview.append(pictureToggle(made));
    parts.push(preview);
  }
  if (timed(file)) {
    parts.push(controls());
    parts.push(timeline(file));
  }
  if (facts) {
    view.parts.compare = compare(file);
    parts.push(view.parts.compare);
  }
  column.replaceChildren(...parts);
  if (view.parts.timeline) {
    place();
    showFrame();
  }
  if (view.native && !view.media) attachNative();
  showPlaying();
  setSound(session.volume, session.muted);
  showNote();
  showTrim();
  fillStrip();
  fillWave();
  load(view);
}

studio.events.addEventListener('files', render);
column.addEventListener('keydown', (event) => {
  if (!view?.parts.play || ownsKey(event.target, event.key) || event.ctrlKey || event.metaKey || event.altKey) return;
  const actions = {
    ' ': togglePlay,
    // K only pauses: with no player yet, it stops waiting for a copy.
    k: () => (active() ? active().pause() : (view.showing === 'result' ? view.file.result : view.file)?.wantsPlay && togglePlay()),
    j: () => setSpeed(nextSpeed(session.speed, -1)),
    l: () => setSpeed(nextSpeed(session.speed, 1)),
    ',': () => stepFrame(-1),
    '.': () => stepFrame(1),
  };
  const action = actions[event.key.toLowerCase()];
  if (!action) return;
  event.preventDefault();
  action();
});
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
