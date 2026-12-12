import { Link } from 'react-router-dom';
import { Bookmark } from 'lucide-react';
import { cleanChapterLabel, cleanDescToGenreAndView } from '../lib/format';
import { coverHeroPhoneSize } from '../lib/covers';

// Phone hero kept at the v0.1.38 layout: daily pick with read and save actions.
export default function HomeMobileHero({ manga, saved, onToggleSave }) {
  if (!manga) {
    return (
      <section className="mobile-hero animate-fade-in" aria-label="Rekomendasi utama">
        <div className="mobile-hero-skeleton" aria-hidden="true">
          <span className="skeleton-shimmer" />
          <span className="skeleton-shimmer" />
          <span className="skeleton-shimmer" />
        </div>
      </section>
    );
  }

  const desc = cleanDescToGenreAndView(manga.desc);
  const to = `/manga/${encodeURIComponent(manga.slug)}`;

  return (
    <section className="mobile-hero animate-fade-in" aria-labelledby="home-hero-title">
      <Link to={to} className="mobile-hero-media" aria-label={`Buka ${manga.title}`}>
        <img
          src={coverHeroPhoneSize(manga.cover)}
          alt=""
          width="1200"
          height="900"
          fetchPriority="high"
          decoding="async"
          onError={(event) => { event.currentTarget.style.display = 'none'; }}
        />
        <span className="mobile-hero-scrim" aria-hidden="true" />
      </Link>

      <div className="mobile-hero-copy">
        <p className="mobile-hero-kicker">Pilihan hari ini</p>
        <h1 id="home-hero-title" className="mobile-hero-title">
          <Link to={to}>{manga.title}</Link>
        </h1>
        <p className="mobile-hero-meta">
          {manga.type || 'Manga'}
          {manga.chapter ? ` · ${cleanChapterLabel(manga.chapter)}` : ''}
        </p>
        {desc && <p className="mobile-hero-desc">{desc}</p>}
        <div className="mobile-hero-actions">
          <Link to={to} className="btn-primary">Baca sekarang</Link>
          <button
            type="button"
            aria-pressed={saved}
            onClick={() => onToggleSave(manga)}
            className="mobile-hero-save"
          >
            <Bookmark className={saved ? 'fill-current' : ''} aria-hidden="true" />
            {saved ? 'Tersimpan' : 'Simpan'}
          </button>
        </div>
      </div>
    </section>
  );
}
