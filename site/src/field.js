// The letters of each `.noise` block fall like rain all the time, and light up and fall from wherever the pointer goes.
// A canvas draws them over the block; without JavaScript, or with less motion, the block stays as the page wrote it.
const LETTERS = 'ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789#+=<>-/$';
const LIT = 700; // ms a letter stays lit
const LINE = 16; // px, the line height of `.noise`
const RAIN = 70; // ms between two drops while the pointer moves
const SHOWER = 220; // ms between two drops that fall by themselves, over all blocks on the screen
const letter = () => LETTERS[Math.floor(Math.random() * LETTERS.length)];

export function fields(blocks) {
  if (!blocks.length || matchMedia('(prefers-reduced-motion: reduce)').matches) return;
  // Canvas takes no CSS variables, so a hidden element turns the accent into a color it can use.
  const probe = document.createElement('i');
  probe.hidden = true;
  probe.style.color = 'var(--ring)';
  document.body.append(probe);
  const all = [...blocks].map(field);
  let pointer = null;
  let frame = 0;
  const tick = (now) => {
    frame = 0;
    const accent = getComputedStyle(probe).color;
    let busy = false;
    for (const one of all) busy = one.step(now, pointer, accent) || busy;
    pointer = null;
    if (busy) frame = requestAnimationFrame(tick);
  };
  addEventListener('pointermove', (event) => {
    pointer = event;
    frame ||= requestAnimationFrame(tick);
  }, { passive: true });
  setInterval(() => {
    const seen = all.filter((one) => one.seen());
    if (!seen.length || document.hidden) return;
    seen[Math.floor(Math.random() * seen.length)].shower(performance.now());
    frame ||= requestAnimationFrame(tick);
  }, SHOWER);
  const redraw = () => all.forEach((one) => one.draw(performance.now()));
  addEventListener('resize', () => all.forEach((one) => one.size()));
  matchMedia('(prefers-color-scheme: dark)').addEventListener('change', redraw);
}

function field(block) {
  const lines = block.textContent.split('\n');
  const canvas = document.createElement('canvas');
  const context = canvas.getContext('2d');
  block.append(canvas);
  block.classList.add('live');
  const lit = new Map();
  const drops = [];
  let cell = 0;
  let last = 0;
  let accent = '';

  function size() {
    const style = getComputedStyle(block);
    const { width, height } = block.getBoundingClientRect();
    const scale = devicePixelRatio || 1;
    canvas.width = width * scale;
    canvas.height = height * scale;
    context.setTransform(scale, 0, 0, scale, 0, 0);
    context.font = `${style.fontSize} ${style.fontFamily}`;
    context.textBaseline = 'middle';
    cell = context.measureText('MMMMMMMMMM').width / 10 + parseFloat(style.letterSpacing || 0);
    draw(performance.now());
  }

  function draw(now) {
    // The block's own letters are hidden once the canvas draws; its caret color keeps their color, resolved.
    const base = getComputedStyle(block).caretColor;
    context.clearRect(0, 0, canvas.width, canvas.height);
    lines.forEach((line, row) => {
      for (let column = 0; column < line.length; column += 1) {
        const on = lit.get(`${column},${row}`);
        const strength = on ? 1 - (now - on.at) / LIT : 0;
        if (strength > 0) {
          context.globalAlpha = strength;
          context.fillStyle = accent;
          context.fillText(on.letter, column * cell, row * LINE + LINE / 2);
          context.globalAlpha = 1;
        } else if (line[column] !== ' ') {
          context.fillStyle = base;
          context.fillText(line[column], column * cell, row * LINE + LINE / 2);
        }
      }
    });
  }

  function light(column, row, now) {
    if (row >= 0 && row < lines.length && column >= 0 && column < (lines[row]?.length ?? 0)) lit.set(`${column},${row}`, { at: now, letter: letter() });
  }

  function step(now, pointer, color) {
    accent = color;
    const box = block.getBoundingClientRect();
    const inside = pointer && pointer.clientX >= box.left && pointer.clientX <= box.right && pointer.clientY >= box.top && pointer.clientY <= box.bottom;
    if (inside) {
      const column = Math.floor((pointer.clientX - box.left) / cell);
      const row = Math.floor((pointer.clientY - box.top) / LINE);
      for (let x = -1; x <= 1; x += 1) for (let y = -1; y <= 1; y += 1) if (Math.random() < 0.6) light(column + x, row + y, now);
      if (now - last > RAIN) {
        last = now;
        drops.push({ column, row, at: now, speed: 0.02 + Math.random() * 0.015 });
      }
    }
    for (let index = drops.length - 1; index >= 0; index -= 1) {
      const drop = drops[index];
      const row = Math.floor(drop.row + (now - drop.at) * drop.speed);
      if (row >= lines.length) drops.splice(index, 1);
      else if (!lit.has(`${drop.column},${row}`) || now - lit.get(`${drop.column},${row}`).at > 60) light(drop.column, row, now);
    }
    for (const [key, on] of lit) if (now - on.at > LIT) lit.delete(key);
    if (!inside && !drops.length && !lit.size && !block.dataset.dirty) return false;
    block.dataset.dirty = lit.size || drops.length ? '1' : '';
    draw(now);
    return Boolean(lit.size || drops.length);
  }

  // A drop that starts by itself, somewhere in the upper half of the block.
  function shower(now) {
    const row = Math.floor(Math.random() * lines.length * 0.5);
    const column = Math.floor(Math.random() * (lines[row]?.length || 1));
    drops.push({ column, row, at: now, speed: 0.012 + Math.random() * 0.012 });
  }

  function seen() {
    const box = block.getBoundingClientRect();
    return box.bottom > 0 && box.top < innerHeight && box.right > 0 && box.left < innerWidth;
  }

  size();
  return { step, size, draw, shower, seen };
}
