import assert from 'node:assert/strict';
import { test } from 'node:test';

import { defaultRecipe, groupOf, groupNeighbour, jobFile, recipeGroups, shownPicture } from '../studio-pure.js';

const outputOf = (name) => name.slice(3).toLowerCase();

test('a queued job is converting', () => assert.equal(groupOf({ job: { state: 'queued' } }), 'converting'));
test('a file with a job in progress is converting', () => assert.equal(groupOf({ job: { state: 'running' } }), 'converting'));
test('a finished job is done', () => assert.equal(groupOf({ job: { state: 'done' } }), 'done'));
test('a cancelled job counts as failed', () => assert.equal(groupOf({ job: { state: 'cancelled' } }), 'failed'));
test('a file without a job is waiting', () => assert.equal(groupOf({ job: null }), 'waiting'));

test('the remembered recipe wins when it still accepts the file', () =>
  assert.equal(defaultRecipe('mov', ['To Mp4', 'To Webm'], { mov: 'To Webm' }, outputOf), 'To Webm'));
test('a remembered recipe that no longer accepts the file is ignored', () =>
  assert.equal(defaultRecipe('mov', ['To Avi', 'To Mp4'], { mov: 'To Webm' }, outputOf), 'To Mp4'));
test('mp4 is the default for video when nothing is remembered', () =>
  assert.equal(defaultRecipe('mov', ['To Avi', 'To Mp4'], {}, outputOf), 'To Mp4'));
test('the first recipe is the default when none is popular', () =>
  assert.equal(defaultRecipe('xyz', ['To Ogg', 'To Avi'], {}, outputOf), 'To Ogg'));
test('a file no recipe accepts has no default', () => assert.equal(defaultRecipe('txt', [], {}, outputOf), null));

const job = { id: 7, input: 'C:/Tatil 2026.mov', preset: 'To Mp4' };

test('a job finds the file that started it', () => {
  const file = { starting: true, job: null, path: 'C:/Tatil 2026.mov', recipe: { name: 'To Mp4' } };
  assert.equal(jobFile([file], job, new Set()), file);
});

test('a job no file started gets a new row', () => assert.equal(jobFile([], job, new Set()), undefined));

test('a job whose row was removed is not added back', () => assert.equal(jobFile([], job, new Set([7])), null));

test('the Result button shows the made file from its start', () =>
  assert.deepEqual(shownPicture('result', 'Tatil.mp4', 'Tatil.mov', 12.5), { path: 'Tatil.mp4', at: 0 }));

test('the Original button shows the file at the playhead', () =>
  assert.deepEqual(shownPicture('original', 'Tatil.mp4', 'Tatil.mov', 12.5), { path: 'Tatil.mov', at: 12.5 }));

test('recipes outside folders group by what they make, then each folder', () =>
  assert.deepEqual(
    recipeGroups([
      { name: 'To Mp3', output: 'mp3' },
      { name: 'To Mp4', output: 'mp4' },
      { name: 'Small/To Mp4', output: 'mp4' },
      { name: 'To Gif', output: 'gif' },
      { name: 'To Pdf', output: 'pdf' },
      { name: 'To Mkv', output: 'mkv' },
      { name: 'Small/Deep/To Webm', output: 'webm' },
      { name: 'video/To Avi', output: 'avi' },
    ]).map(({ kind, folder, items }) => [kind ?? `/${folder}`, items.map((item) => item.text)]),
    [
      ['video', ['To Mp4', 'To Mkv']],
      ['audio', ['To Mp3']],
      ['image', ['To Gif']],
      ['document', ['To Pdf']],
      ['/Small', ['To Mp4', 'Deep/To Webm']],
      ['/video', ['To Avi']],
    ],
  ));

test('a grouped item is the recipe itself', () => {
  const recipe = { name: 'Small/To Mp3', output: 'mp3' };
  assert.equal(recipeGroups([recipe])[0].items[0].recipe, recipe);
});

test('a recipe moves past the next one in its group, not in the file', () => {
  const recipes = [
    { name: 'To Mp3', output: 'mp3' },
    { name: 'To Mp4', output: 'mp4' },
    { name: 'To Wav', output: 'wav' },
  ];
  assert.equal(groupNeighbour(recipes, 0, 1), 2);
  assert.equal(groupNeighbour(recipes, 2, -1), 0);
});

test('the first and last of a group stay put', () => {
  const recipes = [
    { name: 'To Mp3', output: 'mp3' },
    { name: 'To Mp4', output: 'mp4' },
  ];
  assert.equal(groupNeighbour(recipes, 0, -1), -1);
  assert.equal(groupNeighbour(recipes, 0, 1), -1);
});
