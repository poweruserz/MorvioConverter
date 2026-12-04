// The Studio's rules that need no window, so `node --test` can check them.

import { kindOf } from './formats.js';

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

const KINDS = ['video', 'audio', 'image', 'document', 'other'];

/** The text naming a kind of file in `recipeGroups`. */
export const kindLabel = (kind) =>
  ({ video: 'StringVideoName', audio: 'StringAudioName', image: 'StringImageName', document: 'StringDocumentName' })[kind] ?? 'StringMiscName';

/**
 * Recipes as the picker, the Recipes list and Explorer's right-click menu group them: those outside
 * folders under what they make, then each top folder with the rest of the name, in file order.
 * Gives `[{ kind | folder, items: [{ recipe, text }] }]`.
 */
export function recipeGroups(recipes) {
  const groups = new Map(KINDS.map((kind) => [kind, { kind, items: [] }]));
  for (const recipe of recipes) {
    const slash = recipe.name.indexOf('/');
    // A slash keeps a folder named "video" apart from the kind.
    const key = slash < 0 ? kindOf(recipe.output) : `/${recipe.name.slice(0, slash)}`;
    if (!groups.has(key)) groups.set(key, { folder: key.slice(1), items: [] });
    groups.get(key).items.push({ recipe, text: recipe.name.slice(slash + 1) });
  }
  return [...groups.values()].filter((group) => group.items.length);
}

/** Where the recipe at `index` goes when moved by `step` (±1) in its group as shown; -1 at the group's edge. */
export function groupNeighbour(recipes, index, step) {
  const items = recipeGroups(recipes).find((group) => group.items.some(({ recipe }) => recipe === recipes[index]))?.items ?? [];
  const neighbour = items[items.findIndex(({ recipe }) => recipe === recipes[index]) + step]?.recipe;
  return neighbour ? recipes.indexOf(neighbour) : -1;
}
