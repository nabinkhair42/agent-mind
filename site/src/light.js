// The light over the board: the outline of the logo as slow blue waves. Where the pointer passes, the light gets thin and the
// app shines through, until the light has flowed back.
const STEPS = 18;
const LASTS = 950;
const SHADER = `
precision highp float;
uniform vec2 size;
uniform float time, day;
uniform vec3 burst; // Where somebody clicked the download, and how many seconds ago.
uniform vec3 path[${STEPS}]; // Where the pointer was, and how thin the light still is there.

float box(vec2 p, float half_) {
  float corner = half_ * .63;
  vec2 q = abs(p) - half_ + corner;
  return length(max(q, 0.)) + min(max(q.x, q.y), 0.) - corner;
}
// A wide glow that fades to the inside, brighter where the wave passes.
float wave(float d, vec2 p, float turn) {
  float along = .5 + .5 * sin(dot(p, vec2(cos(turn), sin(turn))) * 6. + turn + d * 4.);
  float glow = d < 0. ? exp(d * 8.) : exp(-d * 26.);
  return glow * mix(.06, 1.15, along * along);
}
float hash(vec2 p) { return fract(sin(dot(p, vec2(127.1, 311.7))) * 43758.5453); }
float noise(vec2 p) {
  vec2 i = floor(p), f = fract(p);
  f = f * f * (3. - 2. * f);
  return mix(mix(hash(i), hash(i + vec2(1, 0)), f.x), mix(hash(i + vec2(0, 1)), hash(i + vec2(1, 1)), f.x), f.y);
}
float thread(float d, float at) { return exp(-pow((d - at) / .0016, 2.)); }

void main() {
  float unit = max(size.y, size.x * .62);
  vec2 p = (gl_FragCoord.xy - size * .5) / unit * .66;
  vec2 q = p + .018 * vec2(sin(p.y * 5. + time * .5), cos(p.x * 4. - time * .4));
  float a = box(q - vec2(-.167, .167), .333), b = box(q - vec2(.167, -.167), .333);
  float one = wave(a, q - vec2(-.167, .167), time * .45), two = wave(b, q - vec2(.167, -.167), 2.4 - time * .38);
  float light = one + two;
  float threads = 0.;
  for (int i = 0; i < 4; i++) {
    float at = -.006 - .016 * float(i) - .005 * sin(time * .3 + float(i));
    threads += (thread(a, at) * one + thread(b, at) * two) * (1. - .2 * float(i));
  }
  // It rises when the page opens.
  float dawn = smoothstep(.1, 1.9, time);
  light *= dawn;
  threads *= dawn * dawn;
  // A wave runs out from there and lights the lines up on its way.
  float gone = length((gl_FragCoord.xy - burst.xy) / unit) - burst.z * .62;
  float ring = burst.z > 0. ? exp(-gone * gone / (gone < 0. ? .03 : .0025)) * exp(-burst.z * 1.1) : 0.;
  // Quiet behind the words.
  float calm = smoothstep(.12, .4, length(p * vec2(.95, 1.7)));
  light *= mix(.35, 1., calm);
  threads *= calm * .75 * mix(.2, 1., smoothstep(.08, .22, gl_FragCoord.y / size.y));
  light += ring * (.22 + one + two) * 1.1;
  threads += ring * (thread(a, -.006) + thread(b, -.006) + threads) * 1.6;
  float grain = fract(sin(dot(gl_FragCoord.xy, vec2(12.9898, 78.233)) + floor(time * 12.)) * 43758.5453) - .5;
  light = max(light + grain * .16 * smoothstep(0., .3, light), 0.);

  vec3 night = mix(vec3(.035, .038, .047), vec3(.05, .19, .56), smoothstep(0., .45, light));
  night = mix(night, vec3(.16, .46, .98), smoothstep(.35, .95, light));
  night = mix(night, vec3(.62, .84, 1.), smoothstep(.95, 1.6, light));
  night += threads * vec3(.8, .92, 1.);
  vec3 noon = mix(vec3(.965, .975, .99), vec3(.6, .77, 1.), smoothstep(0., .5, light));
  noon = mix(noon, vec3(.2, .48, .96), smoothstep(.4, 1.2, light));
  noon += threads * .5;
  vec3 color = mix(night, noon, day) + grain * .025;

  vec2 drift = vec2(noise(p * 13. + time * .35), noise(p * 13. + 40. - time * .3)) - .5;
  drift += .45 * (vec2(noise(p * 24. - time * .5), noise(p * 24. + 70. + time * .4)) - .5);
  float thick = 1.;
  for (int i = 0; i < ${STEPS}; i++) {
    vec2 away = (gl_FragCoord.xy - path[i].xy) / unit + drift * .045;
    thick *= 1. - path[i].z * exp(-dot(away, away) / .0034);
  }
  float thin = 1. - thick;
  // The grain of the light breaks up first, so nowhere is an edge.
  float open = smoothstep(.06, .92, thin + grain * .12 * smoothstep(.02, .3, thin) * smoothstep(.95, .5, thin));
  float quiet = calm * smoothstep(.09, .2, gl_FragCoord.y / size.y); // Also behind the bottom row.
  open *= mix(.3, .96, quiet);
  // What was pushed aside gathers around it.
  float gathered = smoothstep(.0, .3, thin) * smoothstep(.8, .25, thin) * mix(.25, 1., quiet);
  color += gathered * mix(vec3(.015, .06, .2), vec3(-.12, -.065, 0.), day);
  gl_FragColor = vec4(color * (1. - open), 1. - open);
}`;

export function shine(canvas) {
  const gl = canvas.getContext('webgl', { antialias: false });
  if (!gl) return; // The gradient of the style sheet stays.
  const program = gl.createProgram();
  const corners = 'attribute vec2 at; void main() { gl_Position = vec4(at, 0., 1.); }';
  for (const [type, source] of [[gl.VERTEX_SHADER, corners], [gl.FRAGMENT_SHADER, SHADER]]) {
    const shader = gl.createShader(type);
    gl.shaderSource(shader, source);
    gl.compileShader(shader);
    gl.attachShader(program, shader);
  }
  gl.linkProgram(program);
  if (!gl.getProgramParameter(program, gl.LINK_STATUS)) return;
  gl.useProgram(program);
  canvas.style.background = 'none'; // Else it would stand in the opening.
  gl.bindBuffer(gl.ARRAY_BUFFER, gl.createBuffer());
  gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([-1, -1, 3, -1, -1, 3]), gl.STATIC_DRAW);
  gl.enableVertexAttribArray(0);
  gl.bindAttribLocation(program, 0, 'at');
  gl.vertexAttribPointer(0, 2, gl.FLOAT, false, 0, 0);
  const at = Object.fromEntries(
    ['size', 'time', 'day', 'path', 'burst'].map((name) => [name, gl.getUniformLocation(program, name)]),
  );
  const still = matchMedia('(prefers-reduced-motion: reduce)');
  const light = matchMedia('(prefers-color-scheme: light)');

  let moved = -9999;
  let clicked = null;
  const path = [];
  const values = new Float32Array(STEPS * 3);

  const draw = (now) => {
    const sharp = Math.min(devicePixelRatio, 1.5);
    const [width, height] = [canvas.clientWidth, canvas.clientHeight].map((side) => Math.round(side * sharp));
    if (canvas.width !== width || canvas.height !== height) {
      Object.assign(canvas, { width, height });
      gl.viewport(0, 0, width, height);
    }
    gl.uniform2f(at.size, width, height);
    gl.uniform1f(at.time, now / 1000);
    gl.uniform1f(at.day, light.matches ? 1 : 0);
    const now_ = performance.now();
    while (path.length && now_ - path[0].when > LASTS && !still.matches) path.shift();
    values.fill(0);
    path.forEach(({ x, y, when }, i) => {
      const left = still.matches ? 1 : 1 - (now_ - when) / LASTS;
      values.set([x * width, (1 - y) * height, 0.92 * left * left * (3 - 2 * left)], i * 3);
    });
    gl.uniform3fv(at.path, values);
    const ago = clicked ? (now_ - clicked.when) / 1000 : 0;
    if (ago > 5) clicked = null;
    gl.uniform3f(at.burst, clicked ? clicked.x * width : 0, clicked ? (1 - clicked.y) * height : 0, clicked ? ago : 0);
    gl.drawArrays(gl.TRIANGLES, 0, 3);
  };
  let last = -99;
  const run = (now) => {
    if (still.matches) return draw(4000);
    // About 30 pictures a second are enough for something this slow, but not under a hand.
    if (now - last > (now - moved < 2500 ? 0 : 30)) {
      draw(now);
      last = now;
    }
    requestAnimationFrame(run);
  };
  const start = () => requestAnimationFrame(run);
  const again = () => still.matches && start();
  still.addEventListener('change', start);
  light.addEventListener('change', again);
  addEventListener('resize', again);
  addEventListener('pointermove', (event) => {
    const frame = canvas.getBoundingClientRect();
    const here = { x: (event.clientX - frame.x) / frame.width, y: (event.clientY - frame.y) / frame.height };
    here.when = moved = performance.now();
    const last = path.at(-1);
    const near = last && Math.hypot((here.x - last.from.x) * frame.width, (here.y - last.from.y) * frame.height) < 26;
    // The newest step stays under the pointer until it has gone far enough to leave it behind.
    if (near) Object.assign(last, here);
    else path.push({ ...here, from: here });
    if (path.length > (still.matches ? 1 : STEPS)) path.shift();
    again();
  });
  document.documentElement.addEventListener('pointerleave', () => still.matches && ((path.length = 0), again()));
  start();
  return {
    pulse(x, y) {
      if (still.matches) return;
      const frame = canvas.getBoundingClientRect();
      moved = performance.now() + 1500; // Every picture while it runs.
      clicked = { x: (x - frame.x) / frame.width, y: (y - frame.y) / frame.height, when: performance.now() };
    },
  };
}
