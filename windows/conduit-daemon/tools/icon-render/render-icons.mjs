import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { Resvg } from '@resvg/resvg-js';

const here = path.dirname(fileURLToPath(import.meta.url));
const assets = path.resolve(here, '..', '..', 'assets');

// Unified full-color Microsoft Phone Link-inspired Fluent vector icon.
// Works crisply on both dark and light taskbars, tray areas, Explorer, and title bars
// without fragile monochrome dark/light icon swapping.
const brandSizes = [16, 20, 24, 30, 32, 36, 40, 48, 60, 64, 72, 80, 96, 256];
const traySizes = [16, 20, 24, 32, 40, 48, 64];
const explorerSizes = [16, 20, 24, 32, 40, 48];

const colorSvg = fs.readFileSync(path.join(assets, 'conduit-phone-link.svg'), 'utf8');
const bodyWithoutXmlns = colorSvg.replaceAll('http://www.w3.org/2000/svg', '');
if (/<image|<script|https?:/i.test(bodyWithoutXmlns)) {
  throw new Error('The app icon must be a self-contained vector SVG');
}

function render(svg, size) {
  const image = new Resvg(svg, { fitTo: { mode: 'width', value: size } });
  return Buffer.from(image.render().asPng());
}

function writeIco(file, frames) {
  const count = frames.length;
  const header = Buffer.alloc(6 + count * 16);
  header.writeUInt16LE(0, 0);
  header.writeUInt16LE(1, 2);
  header.writeUInt16LE(count, 4);
  let offset = header.length;
  frames.forEach(({ size, png }, index) => {
    const entry = 6 + index * 16;
    header[entry] = size >= 256 ? 0 : size;
    header[entry + 1] = size >= 256 ? 0 : size;
    header[entry + 2] = 0;
    header[entry + 3] = 0;
    header.writeUInt16LE(1, entry + 4);
    header.writeUInt16LE(32, entry + 6);
    header.writeUInt32LE(png.length, entry + 8);
    header.writeUInt32LE(offset, entry + 12);
    offset += png.length;
  });
  fs.writeFileSync(file, Buffer.concat([header, ...frames.map((frame) => frame.png)]));
}

fs.mkdirSync(assets, { recursive: true });

const brandFrames = brandSizes.map((size) => ({ size, png: render(colorSvg, size) }));
const png512 = render(colorSvg, 512);
for (const stem of ['conduit-icon', 'conduit-icon-light', 'conduit-icon-dark']) {
  writeIco(path.join(assets, `${stem}.ico`), brandFrames);
  fs.writeFileSync(path.join(assets, `${stem}.png`), png512);
}

const trayFrames = traySizes.map((size) => ({ size, png: render(colorSvg, size) }));
for (const name of ['conduit-tray-light.ico', 'conduit-tray-dark.ico']) {
  writeIco(path.join(assets, name), trayFrames);
}

const explorerFrames = explorerSizes.map((size) => ({ size, png: render(colorSvg, size) }));
for (const name of ['conduit-explorer-light.ico', 'conduit-explorer-dark.ico']) {
  writeIco(path.join(assets, name), explorerFrames);
}

for (const name of [
  'conduit-icon.png',
  'conduit-icon.ico',
  'conduit-icon-light.png',
  'conduit-icon-light.ico',
  'conduit-icon-dark.png',
  'conduit-icon-dark.ico',
  'conduit-tray-light.ico',
  'conduit-tray-dark.ico',
  'conduit-explorer-light.ico',
  'conduit-explorer-dark.ico',
]) {
  console.log(path.join(assets, name));
}
