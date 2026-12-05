// The player's media elements, the copies of files the window cannot play, and the settings kept
// while the app runs.

const { Channel, convertFileSrc, invoke } = window.__TAURI__.core;

/** Speed, volume and mute, carried from file to file for the session and never saved. */
export const session = { speed: 1, volume: 1, muted: false };

/** Gives `media` the session's speed, volume and mute. */
export function applySession(media) {
  // A new source resets the speed to the default one, so both are set.
  media.defaultPlaybackRate = session.speed;
  media.playbackRate = session.speed;
  media.volume = session.volume;
  media.muted = session.muted;
}

/** A `<video>`, or an `<audio>` when not `video`, reading `path` once the window may read it. */
export async function mediaFor(path, video) {
  await invoke('allow_playback', { path });
  const media = document.createElement(video ? 'video' : 'audio');
  media.preload = 'auto';
  media.preservesPitch = true;
  applySession(media);
  media.src = convertFileSrc(path);
  return media;
}

/**
 * The copy of `file` the window can play, made once per file: `{ promise, fraction, making }`.
 * `onProgress` hears each new fraction; a failed copy is forgotten, so ▶ can try again.
 */
export function copyOf(file, onProgress) {
  if (!file.copy) {
    const copy = { fraction: 0, making: true };
    const progress = new Channel();
    progress.onmessage = (fraction) => {
      copy.fraction = fraction;
      onProgress();
    };
    copy.promise = invoke('playback_copy', { path: file.path, progress }).then(
      (path) => {
        copy.making = false;
        return path;
      },
      (error) => {
        if (file.copy === copy) file.copy = null;
        throw error;
      },
    );
    file.copy = copy;
  }
  return file.copy;
}
