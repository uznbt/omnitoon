import { ArrowLeft } from 'lucide-react';
import { useReaderBack } from '../lib/navigation';

// Loading shell for the reader: skeleton panels plus a real way back, with no
// loading copy. Used both by the lazy route fallback and by Reader itself.
export default function ReaderLoadingSkeleton({ slug }) {
  const goBackToDetail = useReaderBack(slug);

  return (
    <main className="reader-main reader-loading" aria-busy="true">
      <span className="sr-only">Memuat panel</span>
      <div className="reader-loading-top">
        <button
          type="button"
          onClick={goBackToDetail}
          className="reader-loading-back"
          aria-label="Kembali ke detail"
          title="Kembali ke detail"
        >
          <ArrowLeft aria-hidden="true" />
        </button>
        <div className="reader-loading-meta" aria-hidden="true">
          <span className="skeleton-shimmer" />
          <span className="skeleton-shimmer" />
        </div>
      </div>
      <div className="reader-loading-pages" aria-hidden="true">
        {[0, 1, 2].map((index) => (
          <div className="reader-loading-page skeleton-shimmer" key={index} />
        ))}
      </div>
    </main>
  );
}
