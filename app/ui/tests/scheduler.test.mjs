import assert from 'node:assert/strict';
import { test } from 'node:test';

import { limit, perFrame } from '../scheduler.js';

test('the limiter runs at most three tasks at a time', async () => {
  const run = limit(3);
  let active = 0;
  let peak = 0;
  await Promise.all(
    Array.from({ length: 20 }, () =>
      run(async () => {
        active++;
        peak = Math.max(peak, active);
        await new Promise((resolve) => setTimeout(resolve, 5));
        active--;
      }),
    ),
  );
  assert.equal(peak, 3);
});

test('a failed task does not stop the ones after it', async () => {
  const run = limit(1);
  const failed = run(async () => {
    throw new Error('no');
  });
  await assert.rejects(failed);
  assert.equal(await run(async () => 'next'), 'next');
});

test('several calls before the next frame run once', () => {
  const frames = [];
  let runs = 0;
  const soon = perFrame(() => runs++, (callback) => frames.push(callback));
  soon();
  soon();
  soon();
  assert.equal(frames.length, 1);
  frames.shift()();
  assert.equal(runs, 1);
  soon();
  assert.equal(frames.length, 1);
});
