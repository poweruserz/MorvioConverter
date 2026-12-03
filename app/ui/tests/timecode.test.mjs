import assert from 'node:assert/strict';
import { test } from 'node:test';

import { formatTick, formatTime, tickStep } from '../timecode.js';

test('turkish timecodes use a decimal comma', () => assert.equal(formatTime(68.4, 'tr-TR'), '01:08,40'));
test('english timecodes use a decimal point', () => assert.equal(formatTime(222, 'en'), '03:42.00'));
test('hours appear only when needed', () => assert.equal(formatTime(3723, 'en'), '1:02:03.00'));
test('a moment just under a minute rounds up cleanly', () => assert.equal(formatTime(59.999, 'en'), '01:00.00'));
test('ticks drop the hundredths', () => assert.equal(formatTick(90), '01:30'));
test('long ticks show hours', () => assert.equal(formatTick(5400), '1:30:00'));
test('a 3:42 video is marked every 30 seconds', () => assert.equal(tickStep(222), 30));
test('a 5 second clip is marked every second', () => assert.equal(tickStep(5), 1));
