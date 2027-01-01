import { defineCollection } from 'astro:content';
import { glob } from 'astro/loaders';
import { z } from 'astro/zod';

// One file per version in src/content/changelog, named as the version (0.9.1.mdx): that is its address, /changelog/0.9.1.
const changelog = defineCollection({
  loader: glob({
    pattern: '*.mdx',
    base: './src/content/changelog',
    generateId: ({ entry }) => {
      const version = entry.replace(/\.mdx$/, '');
      if (!/^\d+\.\d+\.\d+$/.test(version)) throw new Error(`Changelog "${entry}" must be named as its version, such as 0.9.1.mdx.`);
      return version;
    },
  }),
  schema: z.object({
    title: z.string(),
    // YYYY-MM-DD, the day it was published on GitHub.
    date: z.string().regex(/^\d{4}-\d{2}-\d{2}$/),
    // One line for the list, the page's description and search results.
    summary: z.string(),
    // A picture under public/, with made-up data only.
    cover: z.string().optional(),
    coverAlt: z.string().optional(),
  }),
});

export const collections = { changelog };
