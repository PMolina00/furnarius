#!/usr/bin/env node
// Prints the license notices of the npm packages embedded in the binary: the UI's runtime (non-dev) dependencies
// from ui/package-lock.json, read from ui/node_modules (run `npm ci` in ui/ first). Development tools such as Vite
// or Tailwind are not shipped, so they are not listed. Fails if a shipped package has no license text.
//
//   node scripts/ui-third-party-licenses.mjs > THIRD-PARTY-LICENSES-UI.txt
import { readdirSync, readFileSync } from 'node:fs';
import { join } from 'node:path';

const uiDir = new URL('../ui/', import.meta.url).pathname.replace(/^\/([A-Za-z]:)/, '$1');
const lock = JSON.parse(readFileSync(join(uiDir, 'package-lock.json'), 'utf8'));

const shipped = Object.entries(lock.packages ?? {})
  .filter(([path, meta]) => path.startsWith('node_modules/') && !meta.dev && !meta.devOptional)
  .sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0));

const sections = [];
for (const [path, meta] of shipped) {
  const dir = join(uiDir, path);
  const manifest = JSON.parse(readFileSync(join(dir, 'package.json'), 'utf8'));
  const licenseFile = readdirSync(dir).find((name) => /^(license|licence|copying)(\.|$)/i.test(name));
  if (!licenseFile) {
    console.error(`No license file found for ${manifest.name}@${manifest.version} in ${path}`);
    process.exit(1);
  }
  sections.push(
    [
      '='.repeat(80),
      `${manifest.name} ${manifest.version} (${manifest.license ?? meta.license ?? 'see text'})`,
      manifest.repository?.url ?? manifest.homepage ?? '',
      '-'.repeat(80),
      readFileSync(join(dir, licenseFile), 'utf8').trim(),
      '',
    ].join('\n'),
  );
}

process.stdout.write(
  [
    'THIRD-PARTY SOFTWARE NOTICES - web interface (npm packages embedded in the binary)',
    '',
    ...sections,
  ].join('\n') + '\n',
);
