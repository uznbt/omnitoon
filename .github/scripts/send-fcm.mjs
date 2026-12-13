import { createSign } from 'node:crypto';

// Sends one data-only FCM message to the Android release topic after the
// release job finishes. Data-only keeps the notification under the app's
// control: OmnitoonMessagingService picks the channel and the tap target.
const raw = process.env.FIREBASE_SERVICE_ACCOUNT;
if (!raw || !raw.trim()) {
  console.log('::warning::FIREBASE_SERVICE_ACCOUNT belum diisi; notifikasi push dilewati.');
  process.exit(0);
}

const account = JSON.parse(raw);
if (!account.project_id || !account.client_email || !account.private_key) {
  console.error('::error::FIREBASE_SERVICE_ACCOUNT tidak memuat project_id, client_email, atau private_key.');
  process.exit(1);
}

const base64url = (value) => Buffer.from(value).toString('base64url');
const now = Math.floor(Date.now() / 1000);
const header = base64url(JSON.stringify({ alg: 'RS256', typ: 'JWT' }));
const claims = base64url(JSON.stringify({
  iss: account.client_email,
  scope: 'https://www.googleapis.com/auth/firebase.messaging',
  aud: 'https://oauth2.googleapis.com/token',
  iat: now,
  exp: now + 3600,
}));
const unsigned = `${header}.${claims}`;
const signature = createSign('RSA-SHA256').update(unsigned).sign(account.private_key);
const assertion = `${unsigned}.${signature.toString('base64url')}`;

const tokenResponse = await fetch('https://oauth2.googleapis.com/token', {
  method: 'POST',
  headers: { 'Content-Type': 'application/x-www-form-urlencoded' },
  body: new URLSearchParams({
    grant_type: 'urn:ietf:params:oauth:grant-type:jwt-bearer',
    assertion,
  }),
});
if (!tokenResponse.ok) {
  throw new Error(`OAuth gagal (${tokenResponse.status}): ${await tokenResponse.text()}`);
}
const { access_token: accessToken } = await tokenResponse.json();

const tag = process.env.RELEASE_TAG || process.env.GITHUB_REF_NAME || '';
const version = tag.replace(/^v/, '') || 'baru';
const title = `Omnitoon v${version} tersedia`;
const body = 'Versi baru sudah bisa dipasang. Ketuk untuk membuka Pengaturan > Pembaruan.';

const messageResponse = await fetch(
  `https://fcm.googleapis.com/v1/projects/${account.project_id}/messages:send`,
  {
    method: 'POST',
    headers: {
      Authorization: `Bearer ${accessToken}`,
      'Content-Type': 'application/json',
    },
    body: JSON.stringify({
      message: {
        topic: 'omnitoon-release',
        data: {
          title,
          body,
          url: 'https://omnitoon.my.id/settings',
        },
        android: { priority: 'high' },
      },
    }),
  },
);
const result = await messageResponse.text();
if (!messageResponse.ok) {
  throw new Error(`FCM gagal (${messageResponse.status}): ${result}`);
}
console.log(`Notifikasi ${tag || version} terkirim: ${result}`);
