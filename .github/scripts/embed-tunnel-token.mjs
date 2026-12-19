#!/usr/bin/env node
// Seals the Cloudflare Tunnel token with a passphrase-derived AES-256-GCM key.
// The token and passphrase never reach the app bundle. The resulting JSON is
// uploaded to the public `node-data` release and fetched only after the user
// types `kunci <passphrase>`.
//
// The vault carries the random salt, nonce, sealed chunks, and the PBKDF2
// iteration count. The AES key is derived at runtime, so the public vault alone
// cannot recover the tunnel token.
import { createCipheriv, createDecipheriv, pbkdf2Sync, randomBytes } from 'node:crypto';
import {
  existsSync,
  mkdirSync,
  readFileSync,
  readdirSync,
  unlinkSync,
  writeFileSync,
} from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const repoRoot = resolve(dirname(fileURLToPath(import.meta.url)), '../..');
const appDir = join(repoRoot, 'komiku-reader/src-tauri/gen/android/app');
const legacyDirs = [
  join(appDir, 'src/main/assets/vault'),
  join(repoRoot, 'komiku-reader/src-tauri/resources/vault'),
  join(appDir, 'src/main/res/raw'),
];
const legacyFiles = [
  join(appDir, 'token.vault.properties'),
  join(appDir, 'src/main/java/com/toonamora/reader/TokenVaultData.kt'),
];
const chunkPattern = /^tkn_[0-9a-f]{8}\.bin$/;
const CHUNKS = 8;
const ITERATIONS = 600_000;

function readSecret(envName, propertiesName) {
  const fromEnv = (process.env[envName] || '').trim();
  if (fromEnv) return fromEnv;

  const properties = join(repoRoot, 'komiku-reader/src-tauri/gen/android/local.properties');
  if (!existsSync(properties)) return '';
  const prefix = `${propertiesName}=`;
  for (const line of readFileSync(properties, 'utf8').split(/\r?\n/)) {
    if (line.startsWith(prefix)) return line.slice(prefix.length).trim();
  }
  return '';
}

function clearLegacy() {
  for (const dir of legacyDirs) {
    if (!existsSync(dir)) continue;
    for (const name of readdirSync(dir)) {
      if (chunkPattern.test(name) || name === 'manifest.json') {
        unlinkSync(join(dir, name));
      }
    }
  }
  for (const path of legacyFiles) {
    if (existsSync(path)) unlinkSync(path);
  }
}

function parseArgs(argv) {
  const args = { clear: false, json: process.env.TOONAMORA_VAULT_JSON || '' };
  for (let index = 0; index < argv.length; index += 1) {
    const value = argv[index];
    if (value === '--clear') {
      args.clear = true;
    } else if (value === '--json') {
      args.json = argv[index + 1] || '';
      index += 1;
    } else if (value.startsWith('--json=')) {
      args.json = value.slice('--json='.length);
    }
  }
  return args;
}

const args = parseArgs(process.argv.slice(2));

if (args.clear) {
  clearLegacy();
  console.log('vault: cleared');
  process.exit(0);
}

if (!args.json) {
  console.error('usage: node .github/scripts/embed-tunnel-token.mjs --json <path>');
  console.error('       node .github/scripts/embed-tunnel-token.mjs --clear');
  process.exit(1);
}

const token = readSecret('TOONAMORA_TUNNEL_TOKEN', 'TOONAMORA_TUNNEL_TOKEN');
if (!token) {
  clearLegacy();
  console.log('vault: reader-only (token kosong)');
  process.exit(0);
}

const passphrase = readSecret('TOONAMORA_TUNNEL_PASSPHRASE', 'TOONAMORA_TUNNEL_PASSPHRASE');
if (!passphrase) {
  clearLegacy();
  throw new Error(
    'TOONAMORA_TUNNEL_PASSPHRASE kosong. Token tidak boleh disegel dengan kunci yang ikut dikirim.',
  );
}

const salt = randomBytes(16);
const nonce = randomBytes(12);
const key = pbkdf2Sync(passphrase, salt, ITERATIONS, 32, 'sha256');
const cipher = createCipheriv('aes-256-gcm', key, nonce);
const sealed = Buffer.concat([
  cipher.update(token, 'utf8'),
  cipher.final(),
  cipher.getAuthTag(),
]);

const verify = createDecipheriv('aes-256-gcm', key, nonce);
verify.setAuthTag(sealed.subarray(sealed.length - 16));
const roundTrip = Buffer.concat([
  verify.update(sealed.subarray(0, sealed.length - 16)),
  verify.final(),
]).toString('utf8');
if (roundTrip !== token) {
  clearLegacy();
  throw new Error('vault self-check gagal');
}
key.fill(0);

clearLegacy();

// Split the ciphertext into small base64 chunks. This keeps the JSON readable
// and mirrors the previous vault layout without shipping separate files.
const chunkCount = Math.min(CHUNKS, sealed.length);
const base = Math.floor(sealed.length / chunkCount);
const extra = sealed.length % chunkCount;
const chunks = [];
let offset = 0;
for (let index = 0; index < chunkCount; index += 1) {
  const length = base + (index < extra ? 1 : 0);
  chunks.push(sealed.subarray(offset, offset + length).toString('base64'));
  offset += length;
}

const vault = {
  version: 2,
  kdf: 'pbkdf2-sha256',
  iterations: ITERATIONS,
  salt: salt.toString('base64'),
  nonce: nonce.toString('base64'),
  chunks,
};

mkdirSync(dirname(args.json), { recursive: true });
writeFileSync(args.json, `${JSON.stringify(vault, null, 2)}\n`);

console.log(
  `vault: ${args.json}, ${chunks.length} bagian, ${sealed.length} byte tersegel, PBKDF2 ${ITERATIONS}x`,
);
