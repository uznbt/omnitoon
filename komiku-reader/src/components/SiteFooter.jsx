const DOWNLOAD_SITE = 'https://download.toonamora.my.id';

const FOOTER_LINKS = [
  { label: 'Android', href: `${DOWNLOAD_SITE}/android` },
  { label: 'Windows', href: `${DOWNLOAD_SITE}/windows` },
  { label: 'macOS', href: `${DOWNLOAD_SITE}/macos` },
  { label: 'Linux', href: `${DOWNLOAD_SITE}/linux` },
  { label: 'Cara pasang', href: `${DOWNLOAD_SITE}/pasang` },
  { label: 'FAQ', href: `${DOWNLOAD_SITE}/faq` },
  { label: 'Sumber', href: `${DOWNLOAD_SITE}/sumber` },
  { label: 'GitHub', href: 'https://github.com/uznbt/toonamora' },
  { label: 'Rilis', href: 'https://github.com/uznbt/toonamora/releases' },
  { label: 'Lisensi', href: 'https://github.com/uznbt/toonamora/blob/main/LICENSE' },
];

export default function SiteFooter() {
  return (
    <footer className="site-footer">
      <div className="footer-wordmark footer-wrap" aria-hidden="true">
        <img
          className="footer-ink"
          src="/assets/brand/wordmark-all-ink.webp?v=2"
          width="1472"
          height="274"
          alt=""
          loading="lazy"
          decoding="async"
        />
        <img
          className="footer-light"
          src="/assets/brand/wordmark-paper.webp?v=2"
          width="1472"
          height="274"
          alt=""
          loading="lazy"
          decoding="async"
        />
      </div>
      <div className="footer-row footer-wrap">
        <p>ToonAmora. Rak baca manga untuk Android dan desktop.</p>
        <nav aria-label="Tautan footer">
          {FOOTER_LINKS.map((link) => (
            <a
              key={link.label}
              href={link.href}
              target="_blank"
              rel="noopener noreferrer"
            >
              {link.label}
            </a>
          ))}
        </nav>
      </div>
    </footer>
  );
}
