/** A small, fixed pixel landscape for the title and character sheet.
 * One drawing per canvas, with no external artwork or animation loop. */
export function horizon() {
  const canvas = document.createElement('canvas');
  canvas.className = 'crt-horizon';
  canvas.width = 480;
  canvas.height = 100;
  canvas.setAttribute('aria-hidden', 'true');
  const ctx = canvas.getContext('2d');
  if (!ctx) return canvas;

  let state = 603;
  const rand = (n) => {
    state = (Math.imul(state, 1664525) + 1013904223) >>> 0;
    return Math.floor((state / 4294967296) * n);
  };
  const rect = (x, y, w, h, color) => {
    ctx.fillStyle = color;
    ctx.fillRect(Math.floor(x), Math.floor(y), w, h);
  };
  const line = (x, y, endX, endY, color) => {
    const steps = Math.max(Math.abs(endX - x), Math.abs(endY - y));
    for (let i = 0; i <= steps; i++) {
      const t = i / Math.max(steps, 1);
      rect(x + (endX - x) * t, y + (endY - y) * t, 1, 1, color);
    }
  };
  const sky = ctx.createLinearGradient(0, 0, 0, 90);
  ['#070e1a', '#142941', '#3a516c', '#ad6c69', '#e99968', '#ffbf79'].forEach(
    (color, i) => sky.addColorStop(i / 5, color),
  );
  rect(0, 0, 480, 100, sky);
  for (let i = 0; i < 66; i++) rect(rand(480), rand(37), 1, 1, rand(4) ? '#60778b' : '#c9e4ec');
  for (let y = -18; y <= 18; y++) {
    const r = Math.floor(Math.sqrt(18 * 18 - y * y));
    rect(292 - r, 54 + y, r * 2 + 1, 1, y < 5 ? '#ffdfa0' : '#ffc483');
  }
  for (let i = 0; i < 32; i++) {
    const x = rand(480);
    const y = 21 + rand(42);
    const w = 9 + rand(58);
    rect(x, y, w, 1, '#152a4059');
    if (i % 3 === 0) rect(x + 5, y - 2, Math.floor(w / 2), 2, '#29355061');
  }
  for (let i = 0; i < 11; i++) {
    const x = 316 + rand(45);
    const y = 26 + rand(19);
    line(x, y, x + 2, y + 1, '#121d2b');
    line(x + 2, y + 1, x + 4, y, '#121d2b');
  }
  for (let layer = 0; layer < 2; layer++) {
    const color = ['#554656', '#242b40'][layer];
    for (let x = -5; x < 480; ) {
      const w = 4 + rand(11);
      const height = 3 + rand(8) + Math.floor((1 + Math.cos((x - 175) / 40)) * rand(18));
      const y = 79 + layer * 4 - height;
      rect(x, y, w, height, color);
      if (!rand(3)) rect(x + 1, y - 2, 3, 2, color);
      if (!rand(4)) rect(x + 2, y - 5, 1, 5, color);
      for (let v = y + 2; v < 76; v += 4) {
        for (let u = x + 2; u < x + w - 1; u += 3) {
          if (rand(10) === 0) rect(u, v, 1, 2, '#e99a67');
        }
      }
      x += w + rand(3);
    }
  }
  const ink = '#080f19';
  // The broken transmission mast, guy wires and aircraft warning lights.
  for (const x of [187, 192]) line(x, 72, 190, 26, '#192335');
  line(190, 35, 173, 73, '#192335');
  line(190, 35, 206, 73, '#192335');
  rect(189, 37, 4, 2, '#192335');
  rect(190, 24, 1, 2, '#ff725a');
  const pine = (x, y, h, color) => {
    rect(x, y - h, 1, h, color);
    for (let k = 3; k < h - 2; k++) {
      const w = Math.floor((k * 0.2 + rand(2)) * (0.6 + (k % 5) / 10));
      rect(x - w, y - h + k, 2 * w + 1, 1, color);
    }
  };
  for (let x = 0; x < 490; x += 3 + rand(5)) {
    const h = 4 + rand(10) + Math.floor(Math.max(0, Math.abs(x - 247) - 150) / 4);
    pine(x, 83, h, '#142032');
  }
  for (let x = 0; x < 480; x++) {
    const y = 82 + Math.round(3 * Math.sin(x * 0.05) + 2 * Math.cos(x * 0.022)) + rand(2);
    rect(x, y, 1, 28, ink);
    if (!rand(4)) rect(x, y - 1 - rand(4), 1, 5, ink);
  }
  for (const [x, y, h] of [[0, 90, 83], [23, 92, 50], [49, 88, 68], [65, 92, 38], [385, 90, 27], [406, 92, 41], [429, 94, 66], [454, 91, 44], [478, 91, 85]]) {
    pine(x, y, h, ink);
  }
  // Roadside posts and sagging power lines.
  for (const [x, y, nextX, nextY] of [[0, 5, 92, 26], [92, 26, 146, 52], [146, 52, 174, 67]]) {
    const size = y < 45 ? 8 : 4;
    rect(nextX, nextY - 2, size === 8 && nextY < 40 ? 3 : 2, 91 - nextY, ink);
    rect(nextX - size, nextY + 1, size * 2 + 2, 2, ink);
    for (const offset of [-size + 1, size]) {
      rect(nextX + offset, nextY - 1, 1, 3, ink);
      for (let u = x; u < nextX; ++u) {
        const t = (u - x) / (nextX - x);
        rect(u + offset, y + (nextY - y) * t + t * (1 - t) * (nextX - x) * 0.48, 1, 1, ink);
      }
    }
  }
  // A traveller with a bedroll and backpack.
  const figure = [
    '     ###  ', '    ##### ', '    ##### ', '     ###  ', ' #######  ', '######### ',
    '##########', '##########', '######## #', '######## #', ' ####### #', '  ###### #',
    '   #####  ', '   ## ##  ', '   ## ##  ', '  ##  ##  ', '  ##   ## ', '  ##   ## ', '  ###  ###',
  ];
  figure.forEach((row, y) => [...row].forEach((v, x) => {
    if (v === '#') rect(246 + x, 63 + y, 1, 1, ink);
  }));
  line(246, 65, 255, 79, ink);
  return canvas;
}
