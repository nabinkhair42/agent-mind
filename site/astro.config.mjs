import node from '@astrojs/node';
import { defineConfig } from 'astro/config';

const domain = process.env.DOMAIN;

export default defineConfig({
  site: domain && `https://${domain}`,
  adapter: node({ mode: 'standalone', bodySizeLimit: 10_000 }),
  // Behind a proxy the form is refused as foreign unless Astro may believe the proxy about the address.
  security: { allowedDomains: domain ? [{ hostname: domain, protocol: 'https' }] : [] },
});
