// Sends the address without leaving the page. Without this script the form still works and ends on the plain answer of the API.
const wait = (time) => new Promise((done) => setTimeout(done, time));

export function join(form, note, light) {
  const [button, status] = [form.querySelector('button'), form.querySelector('[role=status]')];
  const fails = document.querySelector('#fails');

  // The words change behind a short fade.
  const say = async (text) => {
    await note.animate({ opacity: 0, filter: 'blur(4px)' }, { duration: 160, easing: 'ease-out', fill: 'forwards' }).finished;
    note.textContent = text;
    note.animate([{ opacity: 0, filter: 'blur(4px)' }, { opacity: 1, filter: 'blur(0)' }], { duration: 420, easing: 'ease-out', fill: 'forwards' });
  };

  form.addEventListener('submit', async (event) => {
    event.preventDefault();
    if (form.dataset.state) return;
    form.dataset.state = 'sending';
    fails.textContent = '';
    const data = new URLSearchParams(new FormData(form));
    const answer = await fetch(form.action, { method: 'POST', body: data }).catch(() => null);
    if (!answer?.ok) {
      delete form.dataset.state;
      const why = { 400: 'This address is not complete. Check it and try again.', 429: 'Too many tries. Try again in an hour.' };
      fails.textContent = why[answer?.status] ?? 'That did not work. Check your connection and try again.';
      return form.email.focus();
    }
    form.dataset.state = 'sent';
    button.style.width = `${button.offsetWidth}px`; // A width without a number does not glide.
    form.email.disabled = button.disabled = true;
    await wait(180);
    form.dataset.state = 'done';
    button.style.width = '52px';
    status.textContent = 'You’re on the list';
    const { x, y, width, height } = form.getBoundingClientRect();
    light?.pulse(x + width / 2, y + height / 2);
    say(`We’ll email ${data.get('email').trim()} as soon as your copy of AgentMind is ready.`);
  });
}
