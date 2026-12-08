import { originInfo } from '../lib/format';
import jpFlag from '../assets/flags/jp.svg';
import krFlag from '../assets/flags/kr.svg';
import cnFlag from '../assets/flags/cn.svg';

// Windows does not render flag emoji, so the badges use local flag artwork.
// These are the public-domain SVGs from `svg-country-flags`, not emoji.
const FLAGS = { JP: jpFlag, KR: krFlag, CN: cnFlag };

export default function OriginFlag({ type, className = '', decorative = false }) {
  const info = originInfo(type);
  const src = FLAGS[info.code] || jpFlag;
  return (
    <span
      className={`cover-origin cover-origin-flag ${className}`.trim()}
      role={decorative ? undefined : 'img'}
      title={decorative ? undefined : `${info.label} · ${info.country}`}
      aria-label={decorative ? undefined : `${info.label} dari ${info.country}`}
      aria-hidden={decorative ? 'true' : undefined}
    >
      <img src={src} alt="" width="24" height="16" draggable="false" aria-hidden="true" />
    </span>
  );
}
