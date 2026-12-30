import test from 'node:test';
import assert from 'node:assert/strict';
import { systemOf } from './download.js';

const mac = 'Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 Safari/537.36';
const windows = 'Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 Chrome/131.0 Safari/537.36';
const linux = 'Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 Chrome/131.0 Safari/537.36';
const android = 'Mozilla/5.0 (Linux; Android 15; Pixel 9) AppleWebKit/537.36 Chrome/131.0 Mobile Safari/537.36';
const iphone = 'Mozilla/5.0 (iPhone; CPU iPhone OS 18_0 like Mac OS X) AppleWebKit/605.1.15 Mobile/15E148';

for (const [name, input, wanted] of [
  ['Mac', { platform: 'MacIntel', userAgent: mac }, 'mac'],
  ['iPad in desktop mode', { platform: 'MacIntel', userAgent: mac, touch: 5 }, null],
  ['Windows', { platform: 'Win32', userAgent: windows }, 'windows'],
  ['Windows from user agent data', { platform: 'Windows', userAgent: windows }, 'windows'],
  ['Linux', { platform: 'Linux x86_64', userAgent: linux }, 'linux'],
  ['Android phone', { platform: 'Linux armv8l', userAgent: android, touch: 5 }, null],
  ['iPhone', { platform: 'iPhone', userAgent: iphone, touch: 5 }, null],
  ['Chrome OS', { platform: 'Linux x86_64', userAgent: `${linux} CrOS` }, null],
  ['Unknown', {}, null],
]) {
  test(name, () => assert.equal(systemOf(input), wanted));
}
