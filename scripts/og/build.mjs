// Renders the site's share image and PNG icons into website/. Run: node scripts/og/build.mjs
// Needs playwright and ImageMagick's `convert` (to shrink the PNGs). Not part of CI.
import { createRequire } from 'node:module';
import { execFileSync } from 'node:child_process';
import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';

const { chromium } = createRequire(import.meta.url)('playwright');
const here = (p) => fileURLToPath(new URL(p, import.meta.url));
const out = (n) => here('../../website/' + n);
const shrink = (file, colors) =>
  execFileSync('convert', [file, '-colors', String(colors), '-strip', 'PNG8:' + file]);

const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { width: 1200, height: 630 } });
await page.goto('file://' + here('./share.html'));
await page.evaluate(() => document.fonts.ready);
await page.screenshot({ path: out('og.png') });
shrink(out('og.png'), 32);

const svg = readFileSync(out('favicon.svg'), 'utf8');
// iOS rounds the corners itself, so the touch icon is a full-bleed square; the others keep the mark's own corners.
const square = svg.replace(' rx="8"', '');
for (const [name, size, markup] of [
  ['apple-touch-icon.png', 180, square],
  ['icon-192.png', 192, svg],
  ['icon-512.png', 512, svg],
]) {
  await page.setViewportSize({ width: size, height: size });
  await page.setContent(
    `<style>*{margin:0}svg{display:block;width:${size}px;height:${size}px}</style>${markup}`,
  );
  await page.screenshot({ path: out(name), omitBackground: true });
  shrink(out(name), 8);
}
await browser.close();
