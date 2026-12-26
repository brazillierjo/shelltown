// Build of the web core. Two documents: the main page and the isolated panel frame.
//
// Nothing external, nothing inline: the shelltown:// scheme serves these files with a strict CSP (native/Host/ResourcePolicy.swift),
// which refuses eval, remote code, inline scripts and styles, and data: images.
//
// Modes: `production` for the final build, `test` for the test build (probes, development WebSocket transport).
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { defineConfig } from 'vite';

const here = import.meta.dirname;
const product = JSON.parse(readFileSync(resolve(here, '../shared/product.json'), 'utf8')) as { name: string };

// The version comes from the root VERSION file; the build number from scripts/build-app.sh (empty outside a build).
const version = readFileSync(resolve(here, '../VERSION'), 'utf8').trim();
const build = process.env.SHELLTOWN_BUILD ?? '';

const developmentCors = { origin: ['null', /^http:\/\/(127\.0\.0\.1|localhost)(:\d+)?$/] };

export default defineConfig(({ mode }) => ({
  root: here,
  base: './',
  define: {
    __SHELLTOWN_TEST__: JSON.stringify(mode === 'test'),
    __SHELLTOWN_DEV_TRANSPORT__: JSON.stringify(mode !== 'production'),
    __SHELLTOWN_PRODUCT_NAME__: JSON.stringify(product.name),
    __SHELLTOWN_VERSION__: JSON.stringify(version),
    __SHELLTOWN_BUILD__: JSON.stringify(build),
  },
  plugins: [
    {
      name: 'shelltown-product-name',
      transformIndexHtml: (html: string) => html.replaceAll('%PRODUCT_NAME%', product.name),
    },
  ],
  build: {
    target: 'es2022',
    // Read by scripts/web-manifest.mjs: the isolated frame's files, compiled into the host.
    manifest: true,
    // A data: image would be refused by the CSP: everything stays a file.
    assetsInlineLimit: 0,
    // No <link rel=modulepreload>: in the opaque-origin frame, WebKit makes it fail with a CORS error, and that failure
    // stays attached to the module (observed on macOS 27.2). The polyfill, for its part, would inject inline code.
    modulePreload: false,
    chunkSizeWarningLimit: 2000,
    rollupOptions: {
      input: {
        index: resolve(here, 'index.html'),
        'panel-frame': resolve(here, 'panel-frame.html'),
      },
    },
  },
  // Development only. The panel frame has an opaque origin: its modules go out with `Origin: null`.
  // The server listens only on 127.0.0.1 and serves only source code, never data.
  server: { host: '127.0.0.1', strictPort: true, port: 5173, cors: developmentCors },
  preview: { host: '127.0.0.1', strictPort: true, port: 4173, cors: developmentCors },
  test: {
    environment: 'node',
    include: ['src/**/*.test.ts'],
  },
}));
