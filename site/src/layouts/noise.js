// Letters scattered over a grid for the background of a picture, the same on every build.
export function noise(seed, columns, rows) {
  const letters = 'ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789#+=<>-/$';
  let state = seed;
  const next = () => (state = (Math.imul(state, 1103515245) + 12345) >>> 0) / 4294967296;
  let text = '';
  for (let row = 0; row < rows; row += 1) {
    for (let column = 0; column < columns; column += 1) text += next() < 0.24 ? letters[Math.floor(next() * letters.length)] : ' ';
    text += '\n';
  }
  return text;
}
