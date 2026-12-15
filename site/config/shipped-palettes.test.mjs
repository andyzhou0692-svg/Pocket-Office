import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import { initSync, Office } from '../public/wasm/pixtuoid_web.js';

test('the shipped office renders a distinct palette for each site theme', () => {
  const engine = initSync({
    module: readFileSync(new URL('../public/wasm/pixtuoid_web_bg.wasm', import.meta.url)),
  });
  const themes = JSON.parse(readFileSync(new URL('../src/themes.json', import.meta.url), 'utf8'));
  const frame = (...selections) => {
    const office = new Office(1);
    try {
      for (const id of selections) office.set_theme(id);
      office.step(Date.UTC(2026, 0, 10, 12), 160, 100);
      const rgba = new Uint8Array(engine.memory.buffer, office.frame_ptr(), office.frame_len());
      return createHash('sha256').update(rgba).digest('hex');
    } finally {
      office.free();
    }
  };
  const palettes = themes.map(({ id }) => frame(id));
  assert.equal(new Set(palettes).size, themes.length, 'site palettes must look distinct');
  // Unknown names silently keep the previous palette, even with a valid wasm/glue pair.
  for (const [i, { id }] of themes.entries()) {
    const other = themes[(i + 1) % themes.length].id;
    assert.equal(frame(other, id), palettes[i], `shipped renderer did not switch to ${id}`);
  }
});
