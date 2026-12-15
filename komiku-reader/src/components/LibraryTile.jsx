import { Trash2 } from 'lucide-react';
import MangaCard from './MangaCard';

export default function LibraryTile({
  manga,
  to,
  progress = null,
  description,
  onRemove,
  removeLabel,
}) {
  return (
    <div className="library-tile">
      <MangaCard
        manga={manga}
        to={to}
        progress={progress}
        description={description}
      />
      {onRemove && (
        <button
          type="button"
          className="library-remove"
          onClick={onRemove}
          aria-label={removeLabel}
          title={removeLabel}
        >
          <Trash2 aria-hidden="true" />
        </button>
      )}
    </div>
  );
}
