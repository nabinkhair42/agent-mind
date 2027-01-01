import { defineConfig } from 'astro/config';
import mdx from '@astrojs/mdx';

// MDX for the changelog, so an entry can hold a picture or a component; it is turned into plain HTML at build time.
export default defineConfig({ integrations: [mdx()] });
