import { loadServiceAccount, getAccessToken, sendMessage } from './fcm.mjs';

// Sends one data-only FCM message to the release topic. Data-only keeps the
// notification under the app's control: ToonAmoraMessagingService picks the
// channel, the grouping, and the tap target.
const account = loadServiceAccount();
if (!account) {
  console.log('::warning::FIREBASE_SERVICE_ACCOUNT belum diisi; notifikasi push dilewati.');
  process.exit(0);
}

const tag = process.env.RELEASE_TAG || process.env.GITHUB_REF_NAME || '';
const version = tag.replace(/^v/, '') || 'baru';
const title = process.env.FCM_TITLE || `ToonAmora v${version} tersedia`;
const body = process.env.FCM_BODY
  || 'Versi baru sudah bisa dipasang. Ketuk untuk membuka Pengaturan > Pembaruan.';
const topic = process.env.FCM_TOPIC || 'toonamora-release';
const url = process.env.FCM_URL || 'https://toonamora.my.id/settings';
const kind = process.env.FCM_KIND || 'release';

const accessToken = await getAccessToken(account);
const result = await sendMessage(account, accessToken, {
  topic,
  data: { kind, title, body, url },
  android: { priority: 'high' },
});
console.log(`Notifikasi ${tag || version} terkirim ke ${topic}: ${result}`);
