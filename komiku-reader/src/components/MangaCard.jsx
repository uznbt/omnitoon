import { Link } from 'react-router-dom';
import { useState } from 'react';
import {
  cleanChapterLabel,
  cleanDescToGenreAndView,
  isColored,
} from '../lib/format';
import OriginFlag from './OriginFlag';

export function CoverBadges({ manga }) {
  const type = (manga?.type || '').toLowerCase();
  const colored = isColored(manga);
  return (
    <span className="manga-tile-badge-left">
      <span
        className={`tile-color ${colored ? 'is-colored' : 'is-monochrome'}`}
        role="img"
        title={colored ? 'Berwarna' : 'Hitam putih'}
        aria-label={colored ? 'Berwarna' : 'Hitam putih'}
      >
        <span className="tile-color-fill" aria-hidden="true" />
      </span>
      <OriginFlag type={type} />
    </span>
  );
}

export default function MangaCard({
  manga,
  to,
  className = '',
  showDescription = true,
  showChapter = true,
  description,
  progress = null,
  onClick,
}) {
  const [coverState, setCoverState] = useState(manga?.cover ? 'loading' : 'none');

  if (!manga) return null;

  // Slugs may contain '/' or already percent-encoded UTF-8, so the path
  // segment must be encoded exactly like the sitemap and deep links do.
  const target = to || `/manga/${encodeURIComponent(manga.slug)}`;
  const desc = description !== undefined ? description : cleanDescToGenreAndView(manga.desc);
  const chapter = cleanChapterLabel(manga.chapter || manga.latestChapterName);
  const hasFoot = showChapter && (chapter || progress !== null);

  return (
    <Link
      to={target}
      className={`manga-tile group ${className}`.trim()}
      onClick={onClick}
      aria-label={manga.title ? `Buka ${manga.title}` : undefined}
    >
      <span className="manga-tile-cover">
        {manga.cover && (
          <img
            src={manga.cover}
            alt={manga.title || ''}
            loading="lazy"
            decoding="async"
            onLoad={() => setCoverState('loaded')}
            onError={(event) => {
              event.currentTarget.style.display = 'none';
              setCoverState('error');
            }}
          />
        )}
        {coverState !== 'loading' && (
          <span className="manga-tile-badges">
            <CoverBadges manga={manga} />
          </span>
        )}
      </span>

      <span className="manga-tile-body">
        <span className="manga-tile-title line-clamp-2">{manga.title}</span>
        {showDescription && desc && <span className="manga-tile-desc line-clamp-1">{desc}</span>}
        {hasFoot && (
          <span className="manga-tile-foot">
            {progress !== null ? (
              <>
                <span className="manga-tile-progress" aria-hidden="true">
                  <span style={{ width: `${Math.max(0, Math.min(100, progress || 0))}%` }} />
                </span>
                <span className="manga-tile-foot-text">
                  {chapter ? `${chapter} · ` : ''}
                  {progress === 100 ? 'Selesai dibaca' : `Lanjut ${Math.round(progress || 0)}%`}
                </span>
              </>
            ) : (
              <span className="manga-tile-foot-text line-clamp-1">{chapter}</span>
            )}
          </span>
        )}
      </span>
    </Link>
  );
}
