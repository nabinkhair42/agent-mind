// Sets the main button for the visitor's system and shows the first-launch steps after a download starts.
const LABELS = {
  mac: 'Download for Mac',
  windows: 'Download for Windows',
  linux: 'Install on Linux',
};

export function systemOf({ platform = '', userAgent = '', touch = 0 } = {}) {
  if (/Android|iPhone|iPad|iPod|Mobile|Windows Phone|IEMobile|BlackBerry|Opera Mini/i.test(userAgent)) return null;
  if (/Chrome OS|CrOS/i.test(platform) || /CrOS/i.test(userAgent)) return null;
  if (/Mac/i.test(platform) || /Macintosh|Mac OS X/i.test(userAgent)) return touch > 1 ? null : 'mac';
  if (/Win/i.test(platform) || /Windows/i.test(userAgent)) return 'windows';
  if (/Linux|X11/i.test(platform) || /Linux|X11/i.test(userAgent)) return 'linux';
  return null;
}

export function download(button, next, light) {
  const nav = navigator;
  const system = systemOf({
    platform: nav.userAgentData?.platform || nav.platform || '',
    userAgent: nav.userAgent || '',
    touch: nav.maxTouchPoints || 0,
  });

  if (system) {
    document.documentElement.dataset.system = system;
    button.querySelector('span').textContent = LABELS[system];
    if (system !== 'linux') button.href = button.dataset[system];
  }

  let shown = '';
  button.addEventListener('click', () => {
    if (system !== 'mac' && system !== 'windows') return;
    const { x, y, width, height } = button.getBoundingClientRect();
    light?.pulse(x + width / 2, y + height / 2);
    if (shown === system) return;
    shown = system;
    say(next, document.querySelector(`[data-steps="${system}"]`));
  });
}

function say(node, steps) {
  node.replaceChildren(...[...steps.children].map((child) => child.cloneNode(true)));
  if (matchMedia('(prefers-reduced-motion: reduce)').matches) return;
  node.animate(
    [{ opacity: 0, filter: 'blur(4px)' }, { opacity: 1, filter: 'blur(0)' }],
    { duration: 420, easing: 'ease-out', fill: 'forwards' },
  );
}
