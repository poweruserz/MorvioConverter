import assert from 'node:assert/strict';
import { test } from 'node:test';

import { clampTrim, daysAgo, formatTick, formatTime, parseTime, tickStep } from '../timecode.js';

test('turkish timecodes use a decimal comma', () => assert.equal(formatTime(68.4, 'tr-TR'), '01:08,40'));
test('english timecodes use a decimal point', () => assert.equal(formatTime(222, 'en'), '03:42.00'));
test('hours appear only when needed', () => assert.equal(formatTime(3723, 'en'), '1:02:03.00'));
test('a moment just under a minute rounds up cleanly', () => assert.equal(formatTime(59.999, 'en'), '01:00.00'));
test('ticks drop the hundredths', () => assert.equal(formatTick(90), '01:30'));
test('long ticks show hours', () => assert.equal(formatTick(5400), '1:30:00'));
test('a 3:42 video is marked every 30 seconds', () => assert.equal(tickStep(222), 30));
test('a 5 second clip is marked every second', () => assert.equal(tickStep(5), 1));
test('an out point past the end is pulled back', () => assert.deepEqual(clampTrim(10, 999, 222), { start: 10, length: 212 }));
test('in after out swaps them', () => assert.deepEqual(clampTrim(50, 20, 222), { start: 20, length: 30 }));
test('keeping everything is no trim', () => assert.equal(clampTrim(0, 222, 222), null));
test('a cut shorter than a tenth of a second is no trim', () => assert.equal(clampTrim(5, 5.05, 222), null));
test('an in point before the start is pulled forward', () => assert.deepEqual(clampTrim(-3, 20, 222), { start: 0, length: 20 }));
test('typed times read with a decimal comma', () => assert.equal(parseTime('01:08,4', 'tr-TR'), 68.4));
test('typed times read with a decimal point', () => assert.equal(parseTime('1:02:03.5', 'en'), 3723.5));
test('plain seconds are read too', () => assert.equal(parseTime('90', 'en'), 90));
test('text that is not a time is refused', () => assert.equal(parseTime('1:xx', 'en'), null));
test('seconds past 59 in a clock time are refused', () => assert.equal(parseTime('01:75', 'en'), null));

const at = (...parts) => new Date(...parts).getTime() / 1000;

test('a minute after midnight is still today', () => assert.equal(daysAgo(at(2026, 11, 3, 0, 1), new Date(2026, 11, 3, 23, 59)), 0));

test('a minute before midnight is yesterday', () => assert.equal(daysAgo(at(2026, 11, 2, 23, 59), new Date(2026, 11, 3, 0, 1)), 1));

test('days are counted across months', () => assert.equal(daysAgo(at(2026, 10, 30, 12), new Date(2026, 11, 3, 9)), 3));
