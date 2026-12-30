// Sets the main button for the visitor's system and shows the first-launch steps after a download starts.
const LABELS = {
  mac: 'Download for Mac',
  windows: 'Download for Windows',
  linux: 'Install on Linux',
};
const STEPS = {
  mac: '<p><strong>Next:</strong> open the download and drag AgentMind to Applications.</p>'
    + '<p>The first time, the Mac refuses it because it has no certificate from Apple. Then open System Settings &gt; Privacy &amp; Security and choose <strong>Open Anyway</strong>.</p>',
  windows: '<p><strong>Next:</strong> open the download and run the installer.</p>'
    + '<p>When Windows says “Windows protected your PC”, choose <strong>More info &gt; Run anyway</strong>.</p>',
};

export function systemOf({ platform = '', userAgent = '', touch = 0 } = {}) {
  if (/Android|iPhone|iPad|iPod|Mobile|Windows Phone|IEMobile|BlackBerry|Opera Mini/i.test(userAgent)) return null;
  if (/Chrome OS|CrOS/i.test(platform) || /CrOS/i.test(userAgent)) return null;
  if (/Mac/i.test(platform) || /Macintosh|Mac OS X/i.test(userAgent)) return touch > 1 ? null : 'mac';
  if (/Win/i.test(platform) || /Windows/i.test(userAgent)) return 'windows';
  if (/Linux|X11/i.test(platform) || /Linux|X11/i.test(userAgent)) return 'linux';
  return null;
}

export function download(button, needs, next, light) {
  const nav = navigator;
  const system = systemOf({
    platform: nav.userAgentData?.platform || nav.platform || '',
    userAgent: nav.userAgent || '',
    touch: nav.maxTouchPoints || 0,
  });
  const urls = {
    mac: button.dataset.mac,
    windows: button.dataset.windows,
    linux: button.dataset.install,
  };

  if (system) {
    button.querySelector('span').textContent = LABELS[system];
    button.href = urls[system];
    button.dataset.system = system;
    paintNeeds(needs, system, urls);
  }

  let shown = '';
  button.addEventListener('click', () => {
    if (system !== 'mac' && system !== 'windows') return;
    const { x, y, width, height } = button.getBoundingClientRect();
    light?.pulse(x + width / 2, y + height / 2);
    if (shown === system) return;
    shown = system;
    say(next, STEPS[system]);
  });
}

function paintNeeds(needs, current, urls) {
  const items = {
    mac: ['Mac with an Apple chip', urls.mac],
    windows: ['Windows 10 or 11, 64 bit', urls.windows],
    linux: ['Linux', urls.linux],
  };
  const link = (text, href) => {
    const a = document.createElement('a');
    a.href = href;
    a.textContent = text;
    return a;
  };
  const dot = () => document.createTextNode(' · ');
  needs.replaceChildren();
  const here = document.createElement('span');
  here.textContent = items[current][0];
  needs.append(here, dot(), document.createTextNode('Other systems: '));
  for (const [key, [text, href]] of Object.entries(items)) {
    if (key !== current) needs.append(link(text, href), dot());
  }
  needs.append(link('Install steps', urls.linux));
}

async function say(node, html) {
  if (node.firstChild) {
    if (matchMedia('(prefers-reduced-motion: reduce)').matches) {
      node.innerHTML = html;
      return;
    }
    await node.animate(
      [{ opacity: 1, filter: 'blur(0)' }, { opacity: 0, filter: 'blur(4px)' }],
      { duration: 160, easing: 'ease-out', fill: 'forwards' },
    ).finished;
  }
  node.innerHTML = html;
  if (matchMedia('(prefers-reduced-motion: reduce)').matches) return;
  node.animate(
    [{ opacity: 0, filter: 'blur(4px)' }, { opacity: 1, filter: 'blur(0)' }],
    { duration: 420, easing: 'ease-out', fill: 'forwards' },
  );
}
