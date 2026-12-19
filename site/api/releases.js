const REPO = 'uznbt/toonamora';
const REPO_URL = `https://github.com/${REPO}`;
const RELEASES_URL = `${REPO_URL}/releases`;
const API_URL = `https://api.github.com/repos/${REPO}/releases/latest`;

const PLATFORMS = [
  {
    id: 'windows',
    name: 'Windows',
    note: 'Windows 10 dan 11, 64-bit',
    files: [
      {
        test: /setup\.exe$/i,
        label: 'Installer',
        detail: 'NSIS, 64-bit',
        primary: true,
      },
      {
        test: /\.msi$/i,
        label: 'MSI',
        detail: 'Paket Windows Installer',
      },
      {
        test: /windows-x64-portable\.zip$/i,
        label: 'Portable',
        detail: 'Zip, tanpa instalasi',
      },
      {
        test: /^toonamora-desktop\.exe$/i,
        label: 'Exe langsung',
        detail: 'Binary tanpa installer',
      },
    ],
  },
  {
    id: 'macos',
    name: 'macOS',
    note: 'Pilih sesuai chip Mac. Universal berjalan di keduanya.',
    files: [
      {
        test: /macos-universal\.dmg$/i,
        label: 'Universal',
        detail: 'Intel + Apple Silicon',
        primary: true,
      },
      {
        test: /macos-apple-silicon\.dmg$/i,
        label: 'Apple Silicon',
        detail: 'arm64, M1 ke atas',
      },
      {
        test: /macos-intel\.dmg$/i,
        label: 'Intel',
        detail: 'x86_64',
      },
      {
        test: /macos-universal\.zip$/i,
        label: 'Zip universal',
        detail: 'App bundle untuk dipasang manual',
      },
      {
        test: /macos-apple-silicon\.zip$/i,
        label: 'Zip Apple Silicon',
        detail: 'App bundle untuk dipasang manual',
      },
      {
        test: /macos-intel\.zip$/i,
        label: 'Zip Intel',
        detail: 'App bundle untuk dipasang manual',
      },
    ],
  },
  {
    id: 'linux',
    name: 'Linux',
    note: 'Paket 64-bit untuk Debian, Fedora, Arch, dan distro lain.',
    files: [
      {
        test: /\.AppImage$/i,
        label: 'AppImage',
        detail: 'Jalan di sebagian besar distro',
        primary: true,
      },
      {
        test: /\.deb$/i,
        label: 'Debian, Ubuntu',
        detail: '.deb, 64-bit',
      },
      {
        test: /\.rpm$/i,
        label: 'Fedora, openSUSE',
        detail: '.rpm, 64-bit',
      },
      {
        test: /\.pkg\.tar\.zst$/i,
        label: 'Arch',
        detail: 'Paket pacman',
      },
      {
        test: /linux-x86_64-portable\.tar\.gz$/i,
        label: 'Portable',
        detail: 'tar.gz, tanpa instalasi',
      },
    ],
  },
  {
    id: 'android',
    name: 'Android',
    note: 'Android 7.0 ke atas. Pasang lewat file APK.',
    files: [
      {
        test: /ToonAmora-universal\.apk$/i,
        label: 'Universal',
        detail: 'arm64-v8a + armeabi-v7a',
        primary: true,
      },
      {
        test: /ToonAmora-arm64-v8a\.apk$/i,
        label: 'arm64-v8a',
        detail: 'HP 64-bit modern',
      },
      {
        test: /ToonAmora-armeabi-v7a\.apk$/i,
        label: 'armeabi-v7a',
        detail: 'HP 32-bit',
      },
      {
        test: /ToonAmora-x86_64\.apk$/i,
        label: 'x86_64',
        detail: 'Emulator, eksperimental',
      },
    ],
  },
];

function buildPlatforms(assets) {
  const claimed = new Set();

  return PLATFORMS.map((platform) => {
    const files = [];

    for (const definition of platform.files) {
      const match = assets.find(
        (asset) => !claimed.has(asset.name) && definition.test.test(asset.name)
      );
      if (!match) continue;

      claimed.add(match.name);
      files.push({
        name: match.name,
        label: definition.label,
        detail: definition.detail,
        size: match.size,
        url: match.browser_download_url,
        primary: Boolean(definition.primary),
      });
    }

    return {
      id: platform.id,
      name: platform.name,
      note: platform.note,
      files,
    };
  });
}

function checksumUrls(assets) {
  const find = (name) => {
    const match = assets.find((asset) => asset.name === name);
    return match ? match.browser_download_url : null;
  };

  return {
    all: find('SHA256SUMS.txt'),
    apk: find('SHA256SUMS-apk.txt'),
  };
}

async function fetchRelease() {
  const headers = {
    Accept: 'application/vnd.github+json',
    'User-Agent': 'toonamora-download-page',
    'X-GitHub-Api-Version': '2022-11-28',
  };

  if (process.env.GITHUB_TOKEN) {
    headers.Authorization = `Bearer ${process.env.GITHUB_TOKEN}`;
  }

  const response = await fetch(API_URL, {
    headers,
    signal: AbortSignal.timeout(8000),
  });

  if (response.status === 403) {
    throw new Error('github-rate-limit');
  }
  if (!response.ok) {
    throw new Error(`github-${response.status}`);
  }

  return response.json();
}

module.exports = async function handler(request, response) {
  if (request.method !== 'GET') {
    response.setHeader('Allow', 'GET');
    response.status(405).json({ error: 'Metode tidak didukung.' });
    return;
  }

  try {
    const release = await fetchRelease();
    const assets = Array.isArray(release.assets) ? release.assets : [];
    const platforms = buildPlatforms(assets);

    response.setHeader(
      'Cache-Control',
      'public, max-age=0, s-maxage=600, stale-while-revalidate=86400'
    );
    response.status(200).json({
      version: String(release.tag_name || '').replace(/^v/i, ''),
      tag: release.tag_name,
      name: release.name || release.tag_name,
      publishedAt: release.published_at,
      releaseUrl: release.html_url || RELEASES_URL,
      repoUrl: REPO_URL,
      releasesUrl: RELEASES_URL,
      checksums: checksumUrls(assets),
      platforms,
    });
  } catch (error) {
    const reason = String(error?.message || '');
    const message =
      reason === 'github-rate-limit'
        ? 'Batas permintaan GitHub tercapai. Coba lagi beberapa saat lagi.'
        : reason.startsWith('github-')
          ? `GitHub mengembalikan status ${reason.slice(7)}.`
          : 'GitHub tidak bisa dihubungi dari server.';

    response.setHeader('Cache-Control', 'no-store');
    response.status(502).json({ error: message });
  }
};
