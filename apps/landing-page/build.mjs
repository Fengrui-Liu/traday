import { rmSync, writeFileSync } from 'node:fs';
import { build, context } from 'esbuild';

const serve = process.argv.includes('--serve');
const options = {
  entryPoints: {
    index: 'src/index.html',
    styles: 'src/styles.css',
    main: 'src/main.js',
    favicon: 'assets/favicon.ico',
    'brand-mark-small': '../../assets/brand/brand-mark-small.svg',
  },
  bundle: true,
  format: 'iife',
  target: ['safari16.4', 'chrome111', 'firefox113'],
  loader: { '.html': 'copy', '.svg': 'copy', '.png': 'copy', '.ico': 'copy', '.bin': 'binary' },
  outdir: 'dist',
  minify: !serve,
  logLevel: 'info',
};

if (serve) {
  const dev = await context(options);
  await dev.watch();
  await dev.serve({ host: '127.0.0.1', port: 4173, servedir: 'dist' });
} else {
  rmSync('dist', { recursive: true, force: true });
  await build(options);
  writeFileSync('dist/.nojekyll', '');
}
