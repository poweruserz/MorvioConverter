import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';

const strings = JSON.parse(readFileSync(new URL('../strings.json', import.meta.url), 'utf8'));
const english = strings.en;
const placeholders = (text) => [...text.matchAll(/\{\d+\}/g)].map((m) => m[0]).sort();

test('every language has every English key', () => {
  const missing = Object.entries(strings).flatMap(([culture, values]) => Object.keys(english).filter((key) => !(key in values)).map((key) => `${culture}: ${key}`));
  assert.deepEqual(missing, []);
});

test('every translation keeps the placeholders', () => {
  const broken = Object.entries(strings).flatMap(([culture, values]) =>
    Object.keys(english)
      .filter((key) => key in values && placeholders(values[key]).join() !== placeholders(english[key]).join())
      .map((key) => `${culture}: ${key}`),
  );
  assert.deepEqual(broken, []);
});
