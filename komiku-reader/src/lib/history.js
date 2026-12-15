const HISTORY_KEY = 'komiku_history';

export function removeHistoryItem(slug) {
  if (!slug) return;

  let history;
  try {
    const parsed = JSON.parse(localStorage.getItem(HISTORY_KEY) || '[]');
    history = Array.isArray(parsed) ? parsed : [];
  } catch {
    return;
  }

  const next = history.filter((item) => item?.slug !== slug);
  if (next.length === history.length) return;

  try {
    localStorage.setItem(HISTORY_KEY, JSON.stringify(next));
  } catch {
    return;
  }

  window.dispatchEvent(new Event('omnitoon:history'));
  window.dispatchEvent(new CustomEvent('omnitoon:history-remove', { detail: { slug } }));
}
