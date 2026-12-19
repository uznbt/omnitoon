#!/usr/bin/env node
// Builds catalog-manifest.json for the public `catalog-data` release. The app
// downloads this manifest first, then fetches play.db.omz with progress and
// verifies its byte size and SHA-256 before installing it.
import { createHash } from 'node:crypto';
import { existsSync, readFileSync, statSync, writeFileSync } from 'node:fs';
import { basename, resolve } from 'node:path';

function parseArgs(argv) {
  const args = { file: '', out: 'catalog-manifest.json' };
  for (let index = 0; index < argv.length; index += 1) {
    const value = argv[index];
    if (value === '--file') {
      args.file = argv[index + 1] || '';
      index += 1;
    } else if (value === '--out') {
      args.out = argv[index + 1] || '';
      index += 1;
    }
  }
  return args;
}

const args = parseArgs(process.argv.slice(2));
if (!args.file || !args.out) {
  console.error('usage: node .github/scripts/build-catalog-manifest.mjs --file <play.db.omz> --out <catalog-manifest.json>');
  process.exit(1);
}

const path = resolve(args.file);
if (!existsSync(path)) {
  throw new Error(`berkas katalog hilang: ${args.file}`);
}
const name = basename(path);
if (!/^[A-Za-z0-9._-]+\.omz$/.test(name) || name.startsWith('.') || name.includes('..')) {
  throw new Error(`nama berkas katalog tidak valid: ${name}`);
}
const bytes = readFileSync(path);
const size = statSync(path).size;
if (size !== bytes.length || size < 1_000_000 || size > 512 * 1024 * 1024) {
  throw new Error(`ukuran katalog tidak wajar: ${size} byte`);
}
const sha256 = createHash('sha256').update(bytes).digest('hex');

const manifest = {
  version: 1,
  file: name,
  size,
  sha256,
};

const outPath = resolve(args.out);
writeFileSync(outPath, `${JSON.stringify(manifest, null, 2)}\n`);
console.log(`manifest: ${name}, ${size} byte, sha256 ${sha256}`);
console.log(`ditulis: ${outPath}`);
