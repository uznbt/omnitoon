import { useCallback } from 'react';
import { useLocation, useNavigate } from 'react-router-dom';

/**
 * Kembali ke halaman sebelumnya hanya jika sebelumnya memang ada navigasi
 * internal aplikasi. Kalau halaman dibuka langsung dari link eksternal atau
 * tab baru, jangan sampai tombol kembali membawa keluar dari situs.
 */
export function useSmartBack(fallback = '/') {
  const navigate = useNavigate();

  return useCallback(() => {
    const idx = window.history.state?.idx;
    if (typeof idx === 'number' && idx > 0) {
      navigate(-1);
      return;
    }
    navigate(fallback, { replace: true });
  }, [navigate, fallback]);
}

/**
 * Tombol kembali di reader.
 *
 * Kalau reader dibuka dari halaman detail manga, kembali ke entri detail itu
 * (bukan menumpuk detail baru di atas reader, yang bikin tombol kembali
 * terjebak bolak-balik reader <-> detail). Kalau dibuka dari tempat lain,
 * ganti entri reader dengan halaman detail agar tombol kembali berikutnya
 * tetap menuju halaman asal, bukan balik ke reader.
 */
export function useReaderBack(slug) {
  const navigate = useNavigate();
  const location = useLocation();
  const fromDetailIdx = location.state?.fromDetailIdx;
  const isFromDetail = location.state?.fromDetail === slug;

  return useCallback(() => {
    const idx = window.history.state?.idx;

    if (isFromDetail && typeof idx === 'number' && typeof fromDetailIdx === 'number' && idx > fromDetailIdx) {
      navigate(-(idx - fromDetailIdx));
      return;
    }

    navigate(`/manga/${encodeURIComponent(slug)}`, { replace: true });
  }, [navigate, slug, isFromDetail, fromDetailIdx]);
}
