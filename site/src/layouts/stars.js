import { github } from './links.js';

// Asked once per build, so no visitor's browser talks to GitHub; the number is as new as the last build.
// Without an answer (offline, or GitHub's limit of 60 an hour) the button shows no number.
export const stars = fetch(github.replace('https://github.com/', 'https://api.github.com/repos/'), { signal: AbortSignal.timeout(5000) })
  .then((response) => (response.ok ? response.json() : undefined))
  .then((repo) => (Number.isInteger(repo?.stargazers_count) ? repo.stargazers_count : undefined))
  .catch(() => undefined);

// 5 as "5", 1234 as "1.2k", as GitHub writes it.
export const short = (count) => new Intl.NumberFormat('en', { notation: 'compact', maximumFractionDigits: 1 }).format(count).toLowerCase();
