const API_URL = "/api/releases";
const GITHUB_RELEASES = "https://github.com/uznbt/toonamora/releases/latest";

const platformList = document.querySelector("[data-platform-list]");
const platformFilter = platformList?.dataset.platformFilter?.trim() || "";
const jumpRow = document.querySelector("[data-jump-row]");
const statusEl = document.querySelector("[data-status]");
const releaseMeta = document.querySelector("[data-release-meta]");
const primaryDownload = document.querySelector("[data-primary-download]");
const primaryLabel = document.querySelector("[data-primary-label]");
const releaseLink = document.querySelector("[data-release-link]");
const releaseVersion = document.querySelector("[data-release-version]");
const checksumRows = Array.from(document.querySelectorAll("[data-checksum-row]"));
const checksumLinks = Array.from(document.querySelectorAll("[data-checksum-link]"));
const themeToggle = document.querySelector("[data-theme-toggle]");
const themeLabel = document.querySelector("[data-theme-label]");
const themeMeta = document.querySelector('meta[name="theme-color"]');

const PLATFORM_NAMES = {
  windows: "Windows",
  macos: "macOS",
  linux: "Linux",
  android: "Android",
};

const numberFmt = new Intl.NumberFormat("id-ID", {
  maximumFractionDigits: 1,
});

let loadController = null;

function formatSize(bytes) {
  if (!Number.isFinite(bytes) || bytes <= 0) return "";
  const mb = bytes / (1024 * 1024);
  return `${numberFmt.format(mb < 10 ? Math.round(mb * 10) / 10 : Math.round(mb))} MB`;
}

function formatDate(value) {
  const date = new Date(value);
  if (Number.isNaN(date.getTime())) return "";
  return new Intl.DateTimeFormat("id-ID", {
    day: "numeric",
    month: "long",
    year: "numeric",
  }).format(date);
}

function createEl(tag, className, text) {
  const node = document.createElement(tag);
  if (className) node.className = className;
  if (text) node.textContent = text;
  return node;
}

function announce(message) {
  if (!statusEl) return;
  statusEl.textContent = "";
  window.setTimeout(() => {
    statusEl.textContent = message;
  }, 40);
}

function detectPlatform() {
  const ua = navigator.userAgent || "";
  const platform = navigator.userAgentData?.platform || navigator.platform || "";

  if (/android/i.test(ua)) return "android";
  if (/iphone|ipad|ipod/i.test(ua)) return null;
  if (/mac/i.test(platform) && navigator.maxTouchPoints > 1) return null;
  if (/win/i.test(platform)) return "windows";
  if (/mac/i.test(platform)) return "macos";
  if (/linux|x11/i.test(platform)) return "linux";
  return null;
}

function createFileRow(file) {
  const link = createEl("a", file.primary ? "file file-primary" : "file");
  link.href = file.url;

  const label = createEl("span", "file-label", file.label);
  if (file.primary) {
    label.append(
      document.createTextNode(" "),
      createEl("span", "file-tag", "disarankan")
    );
  }

  const detail = createEl("span", "file-detail", file.detail);
  const size = createEl("span", "file-size", formatSize(file.size));
  const action = createEl("span", "file-action", "Unduh");

  link.append(label, detail, size, action);
  return link;
}

function createPlatform(platform) {
  const section = createEl("section", "platform");
  section.id = `platform-${platform.id}`;
  section.setAttribute("aria-labelledby", `${section.id}-title`);

  const head = createEl("div", "platform-head");
  const title = createEl("h3");
  title.id = `${section.id}-title`;
  if (platformFilter) {
    title.textContent = platform.name;
  } else {
    const titleLink = createEl("a", null, platform.name);
    titleLink.href = `/${platform.id}`;
    title.append(titleLink);
  }
  const note = createEl("p", "platform-note", platform.note);
  head.append(title, note);

  const files = createEl("div", "platform-files");

  if (platform.files.length === 0) {
    const empty = createEl("p", "platform-empty");
    empty.append(
      document.createTextNode("Belum ada paket untuk platform ini. "),
      Object.assign(createEl("a", "quiet-link", "Buka rilis di GitHub"), {
        href: GITHUB_RELEASES,
      })
    );
    files.append(empty);
  } else {
    files.append(...platform.files.map(createFileRow));
  }

  section.append(head, files);
  return section;
}

function renderJumpRow(platforms) {
  if (!jumpRow) return;
  jumpRow.replaceChildren();

  for (const platform of platforms) {
    if (platform.files.length === 0) continue;
    const link = createEl("a", null, platform.name);
    link.href = `#platform-${platform.id}`;
    link.setAttribute(
      "aria-label",
      `${platform.name}: ${platform.files.length} paket`
    );
    link.append(createEl("span", "jump-count", String(platform.files.length)));
    jumpRow.append(link);
  }

  jumpRow.hidden = jumpRow.children.length === 0;
}

function updatePrimaryDownload(platforms) {
  if (!primaryDownload || !primaryLabel) return;

  const platformId = platformFilter || detectPlatform();
  const platform = platforms.find((item) => item.id === platformId);
  const file =
    platform?.files.find((item) => item.primary) || platform?.files[0];

  if (!file) {
    primaryDownload.href = "#unduh";
    primaryLabel.textContent = "Lihat paket unduhan";
    primaryDownload.removeAttribute("aria-label");
    return;
  }

  primaryDownload.href = file.url;
  primaryLabel.textContent = `Unduh untuk ${platform.name}`;
  const parts = [file.label, file.detail, formatSize(file.size)].filter(Boolean);
  primaryDownload.setAttribute(
    "aria-label",
    `Unduh untuk ${platform.name}: ${parts.join(", ")}`
  );
}

function updateReleaseMeta(data, platforms) {
  const count = platforms.reduce(
    (total, platform) => total + platform.files.length,
    0
  );
  const date = formatDate(data.publishedAt);
  const parts = [];

  if (data.version) parts.push(`Versi ${data.version}`);
  if (date) parts.push(date);
  if (count > 0) parts.push(`${count} paket`);

  if (releaseMeta) {
    releaseMeta.textContent = parts.join(" · ");
  }

  if (releaseLink && data.releaseUrl) {
    releaseLink.href = data.releaseUrl;
  }

  if (releaseVersion && data.version) {
    releaseVersion.textContent = `v${data.version}`;
  }

  for (const row of checksumRows) {
    const key = row.dataset.checksumRow;
    const url = data.checksums?.[key];
    if (!url) continue;

    row.hidden = false;
    const link = row.querySelector("[data-checksum-link]");
    if (link) link.href = url;
  }

  for (const link of checksumLinks) {
    if (!link.href || link.getAttribute("href") === "#") {
      const row = link.closest("[data-checksum-row]");
      if (row) row.hidden = true;
    }
  }
}

function renderError(message) {
  if (!platformList) return;

  const box = createEl("div", "state state-error");
  box.setAttribute("role", "alert");

  const copy = createEl("p");
  copy.append(
    createEl("strong", null, "Daftar rilis tidak bisa dimuat. "),
    document.createTextNode(message)
  );

  const actions = createEl("div", "state-actions");
  const retry = createEl("button", "button button-quiet", "Coba lagi");
  retry.type = "button";
  retry.addEventListener("click", loadRelease);

  const github = createEl("a", "quiet-link", "Buka rilis di GitHub");
  github.href = GITHUB_RELEASES;

  actions.append(retry, github);
  box.append(copy, actions);

  platformList.replaceChildren(box);
  platformList.setAttribute("aria-busy", "false");
  if (jumpRow) jumpRow.hidden = true;
}

function renderRelease(data) {
  if (!platformList) return;

  const allPlatforms = (Array.isArray(data.platforms) ? data.platforms : [])
    .filter((platform) => Array.isArray(platform.files))
    .map((platform) => ({
      ...platform,
      name: PLATFORM_NAMES[platform.id] || platform.name,
    }))
    .filter((platform) => platform.files.length > 0);

  const platforms = platformFilter
    ? allPlatforms.filter((platform) => platform.id === platformFilter)
    : allPlatforms;

  if (platforms.length === 0) {
    renderError(
      platformFilter
        ? `Rilis terbaru belum memuat paket untuk ${PLATFORM_NAMES[platformFilter] || platformFilter}.`
        : "Rilis terbaru tidak memuat paket yang dikenali."
    );
    return;
  }

  platformList.replaceChildren(...platforms.map(createPlatform));
  platformList.setAttribute("aria-busy", "false");

  renderJumpRow(platforms);
  updatePrimaryDownload(platforms);
  updateReleaseMeta(data, platforms);
  announce(`Daftar unduhan dimuat. Versi ${data.version || "terbaru"}.`);
}

async function loadRelease() {
  if (!platformList) return;

  loadController?.abort();
  loadController = new AbortController();

  platformList.setAttribute("aria-busy", "true");
  if (jumpRow) jumpRow.hidden = true;
  platformList.replaceChildren(
    createEl("p", "state-copy", "Memuat daftar rilis dari GitHub...")
  );

  try {
    const response = await fetch(API_URL, {
      signal: loadController.signal,
      headers: { Accept: "application/json" },
    });

    if (!response.ok) {
      let serverMessage = "";
      try {
        const body = await response.json();
        serverMessage = body?.error || "";
      } catch (error) {
        serverMessage = "";
      }
      throw new Error(
        serverMessage || "Server tidak mengembalikan daftar rilis."
      );
    }

    const data = await response.json();
    if (!data || !Array.isArray(data.platforms)) {
      throw new Error("Format data rilis tidak dikenali.");
    }

    renderRelease(data);
  } catch (error) {
    if (error.name === "AbortError") return;
    const message =
      error instanceof SyntaxError
        ? "Jawaban server tidak bisa dibaca. Coba lagi."
        : error.name === "TypeError"
          ? "Koneksi ke server gagal. Periksa jaringan lalu coba lagi."
          : error.message || "Terjadi kesalahan saat memuat daftar rilis.";
    renderError(message);
  }
}

function readStoredTheme() {
  try {
    const saved = localStorage.getItem("toonamora-site-theme");
    return saved === "ink" || saved === "paper" ? saved : null;
  } catch (error) {
    return null;
  }
}

function storeTheme(theme) {
  try {
    localStorage.setItem("toonamora-site-theme", theme);
  } catch (error) {
    // Tema tetap berlaku untuk sesi ini walau penyimpanan diblokir.
  }
}

function syncThemeUi() {
  const theme = document.documentElement.dataset.theme === "ink" ? "ink" : "paper";
  const target = theme === "ink" ? "terang" : "gelap";

  if (themeLabel) {
    themeLabel.textContent = `Mode ${target}`;
  }

  if (themeToggle) {
    themeToggle.setAttribute("aria-label", `Ganti ke mode ${target}`);
  }

  if (themeMeta) {
    themeMeta.setAttribute("content", theme === "ink" ? "#0f0d0a" : "#f2ece1");
  }
}

function setupThemeToggle() {
  if (!themeToggle) return;

  syncThemeUi();

  themeToggle.addEventListener("click", () => {
    const next =
      document.documentElement.dataset.theme === "ink" ? "paper" : "ink";
    document.documentElement.dataset.theme = next;
    storeTheme(next);
    syncThemeUi();
  });
}

function openDetailsFromHash() {
  const id = location.hash.slice(1);
  if (!id) return;

  const target = document.getElementById(id);
  if (target && target.tagName === "DETAILS") {
    target.open = true;
  }
}

window.addEventListener("hashchange", openDetailsFromHash);
openDetailsFromHash();

setupThemeToggle();
loadRelease();
