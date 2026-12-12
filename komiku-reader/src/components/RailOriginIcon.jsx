import { originCode } from '../lib/format';

// Drawn as diamonds from the start, so the flag symbols sit where they belong
// instead of being cropped out of a rectangle by a clip-path.
const DIAMOND = 'M16 0 32 16 16 32 0 16Z';
const STAR =
  'M0 -5 L1.176 -1.618 L4.755 -1.545 L1.902 0.618 L2.939 4.045 L0 2 L-2.939 4.045 L-1.902 0.618 L-4.755 -1.545 L-1.176 -1.618 Z';

export default function RailOriginIcon({ type }) {
  const code = originCode(type);
  return (
    <svg
      className="rail-origin-flag"
      viewBox="0 0 32 32"
      aria-hidden="true"
      focusable="false"
    >
      {code === 'KR' ? (
        <>
          <path d={DIAMOND} fill="#fff" />
          <path
            d="M9 16A7 7 0 0 1 23 16A3.5 3.5 0 0 1 16 16A3.5 3.5 0 0 0 9 16Z"
            fill="#cd2e3a"
          />
          <path
            d="M9 16A7 7 0 0 0 23 16A3.5 3.5 0 0 1 16 16A3.5 3.5 0 0 0 9 16Z"
            fill="#0047a0"
          />
        </>
      ) : code === 'CN' ? (
        <>
          <path d={DIAMOND} fill="#de2910" />
          <path d={STAR} fill="#ffde00" transform="translate(11.5 11.5) scale(.96)" />
          <path d={STAR} fill="#ffde00" transform="translate(16.8 7.8) scale(.32)" />
          <path d={STAR} fill="#ffde00" transform="translate(19.2 11.2) scale(.32)" />
          <path d={STAR} fill="#ffde00" transform="translate(18.2 14.8) scale(.32)" />
          <path d={STAR} fill="#ffde00" transform="translate(15.2 16.6) scale(.32)" />
        </>
      ) : (
        <>
          <path d={DIAMOND} fill="#fff" />
          <circle cx="16" cy="16" r="7" fill="#bc002d" />
        </>
      )}
      <path className="rail-origin-outline" d={DIAMOND} fill="none" />
    </svg>
  );
}
