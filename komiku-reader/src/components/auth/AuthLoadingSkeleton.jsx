export default function AuthLoadingSkeleton() {
  return (
    <main className="auth-page auth-loading" aria-busy="true">
      <span className="sr-only">Memuat halaman akun</span>
      <div className="auth-glow" aria-hidden="true" />

      <div className="auth-aside auth-loading-aside" aria-hidden="true">
        <span className="auth-loading-brand skeleton-shimmer" />
        <div className="auth-loading-pitch">
          <span className="skeleton-shimmer" />
          <span className="skeleton-shimmer" />
          <span className="skeleton-shimmer" />
          <span className="skeleton-shimmer" />
        </div>
        <span className="auth-loading-foot skeleton-shimmer" />
      </div>

      <section className="auth-panel auth-loading-panel">
        <div className="auth-panel-inner auth-loading-inner" aria-hidden="true">
          <div className="auth-loading-bar">
            <span className="skeleton-shimmer" />
            <span className="skeleton-shimmer" />
          </div>

          <div className="auth-card auth-loading-card">
            <span className="auth-loading-kicker skeleton-shimmer" />
            <span className="auth-loading-title skeleton-shimmer" />
            <span className="auth-loading-title auth-loading-title--short skeleton-shimmer" />
            <span className="auth-loading-lede skeleton-shimmer" />
            <span className="auth-loading-field skeleton-shimmer" />
            <span className="auth-loading-field skeleton-shimmer" />
            <span className="auth-loading-button skeleton-shimmer" />
            <span className="auth-loading-note skeleton-shimmer" />
          </div>
        </div>
      </section>
    </main>
  );
}
