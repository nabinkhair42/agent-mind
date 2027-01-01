import { getCollection } from 'astro:content';

// Every version, newest first: 0.10.0 comes before 0.9.1.
export const releases = async () => (await getCollection('changelog')).sort((a, b) => b.id.localeCompare(a.id, 'en', { numeric: true }));

// "2027-01-01" as "1 January 2027", the same in every time zone.
export const day = (date) => new Date(`${date}T00:00:00Z`).toLocaleDateString('en-GB', { day: 'numeric', month: 'long', year: 'numeric', timeZone: 'UTC' });
