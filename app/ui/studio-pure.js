// The Studio's rules that need no window, so `node --test` can check them.

// Formats most people want, so a new kind of file starts with one of them.
const POPULAR = ['mp4', 'mp3', 'jpg', 'png', 'pdf'];

/** Where a file shows in the queue: waiting, converting, done or failed. */
export function groupOf(file) {
  switch (file.job?.state) {
    case undefined:
      return 'waiting';
    case 'queued':
    case 'running':
      return 'converting';
    case 'done':
      return 'done';
    default:
      return 'failed';
  }
}

/**
 * The recipe a new file starts with: the one last picked for its extension if it still accepts
 * the file, else the most popular output, else the first. `outputOf(name)` is a recipe's output.
 */
export function defaultRecipe(ext, names, remembered, outputOf) {
  if (names.includes(remembered[ext])) return remembered[ext];
  const rank = (name) => {
    const index = POPULAR.indexOf(outputOf(name));
    return index < 0 ? POPULAR.length : index;
  };
  return names.reduce((best, name) => (rank(name) < rank(best) ? name : best), names[0]) ?? null;
}

/**
 * The file a conversion belongs to: the one it was started for; undefined for a job no file
 * started (a right-click), which gets a row of its own; null when its row was removed, its id
 * being in `dismissed`.
 */
export function jobFile(files, job, dismissed) {
  if (dismissed.has(job.id)) return null;
  return (
    files.find((file) => file.job?.id === job.id) ??
    files.find((file) => file.starting && !file.job && file.path === job.input && file.recipe?.name === job.preset)
  );
}

/** What the stage's picture shows: the made file `output` from its start, or the original `path` at `playhead` (null: no timeline). */
export const shownPicture = (which, output, path, playhead) => (which === 'result' ? { path: output, at: 0 } : { path, at: playhead });
