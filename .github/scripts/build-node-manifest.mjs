#!/usr/bin/env node
// Builds node-manifest.json for the public `node-data` release. Every desktop
// connector, the encrypted vault, and the Android helper APKs are listed with
// size and SHA-256 so the app can reject a truncated or mismatched download.
import { createHash } from 'node:crypto';
import { existsSync, readFileSync, statSync, writeFileSync } from 'node:fs';
import { basename, join } from 'node:path';

function parseArgs(argv) {
  const args = { dir: '', version: '' };
  for (let index = 0; index < argv.length; index += 1) {
    const value = argv[index];
    if (value === '--dir') {
      args.dir = argv[index + 1] || '';
      index += 1;
    } else if (value === '--version') {
      args.version = argv[index + 1] || '';
      index += 1;
    }
  }
  return args;
}

const args = parseArgs(process.argv.slice(2));
if (!args.dir || !args.version) {
  console.error('usage: node .github/scripts/build-node-manifest.mjs --dir <dir> --version <tag>');
  process.exit(1);
}

const dir = args.dir;
const version = args.version.replace(/^v/, '');

function describe(name) {
  const path = join(dir, name);
  if (!existsSync(path)) {
    throw new Error(`berkas node hilang: ${name}`);
  }
  const bytes = readFileSync(path);
  const size = statSync(path).size;
  if (size !== bytes.length || size === 0) {
    throw new Error(`berkas node kosong atau berubah: ${name}`);
  }
  return {
    file: basename(name),
    size,
    sha256: createHash('sha256').update(bytes).digest('hex'),
  };
}

const vault = describe('vault.json');

const platforms = {};
const platformFiles = {
  'linux-amd64': 'cloudflared-linux-amd64',
  'linux-arm64': 'cloudflared-linux-arm64',
  'windows-amd64': 'cloudflared-windows-amd64.exe',
  'darwin-amd64': 'cloudflared-darwin-amd64',
  'darwin-arm64': 'cloudflared-darwin-arm64',
};
for (const [key, file] of Object.entries(platformFiles)) {
  platforms[key] = describe(file);
}

const android = {};
const abis = ['arm64-v8a', 'armeabi-v7a', 'x86_64'];
for (const abi of abis) {
  const apk = `ToonAmora-node-${abi}.apk`;
  const metaFile = join(dir, `ToonAmora-node-${abi}.json`);
  if (!existsSync(metaFile)) {
    throw new Error(`metadata APK node hilang: ${basename(metaFile)}`);
  }
  const meta = JSON.parse(readFileSync(metaFile, 'utf8'));
  if (meta.abi !== abi) {
    throw new Error(`ABI ${meta.abi} tidak cocok untuk ${apk}`);
  }
  const versionCode = Number(meta.versionCode) || 0;
  if (versionCode <= 0) {
    throw new Error(`versionCode APK ${apk} tidak valid`);
  }
  android[abi] = {
    ...describe(apk),
    versionCode,
    versionName: String(meta.versionName || version),
  };
}

const manifest = {
  version: 1,
  app: version,
  vault,
  platforms,
  android,
};

writeFileSync(join(dir, 'node-manifest.json'), `${JSON.stringify(manifest, null, 2)}\n`);
console.log(`manifest: ${Object.keys(platforms).length} platform, ${Object.keys(android).length} APK`);
console.log(`vault: ${vault.size} byte, sha256 ${vault.sha256.slice(0, 16)}…`);
