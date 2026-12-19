/**
 * ToonAmora wordmark. The two O's in "Toon" are the kawaii crab's eyes:
 * white circles with the same inward-pointing chevrons as the app icon.
 */
const EYES = {
  left: '25.9,23.6 41.5,33.8 25.9,44',
  right: '38.1,23.6 22.5,33.8 38.1,44',
};

function BrandEye({ side }) {
  return (
    <svg
      className="brand-eye"
      viewBox="0 0 64 64"
      preserveAspectRatio="none"
      aria-hidden="true"
      focusable="false"
    >
      <ellipse
        cx="32"
        cy="32"
        rx="30.6"
        ry="30.6"
        fill="#fbfafd"
        stroke="currentColor"
        strokeWidth="2.8"
      />
      <polyline
        points={EYES[side]}
        fill="none"
        stroke="#2b2a30"
        strokeWidth="10.6"
        strokeLinecap="round"
        strokeLinejoin="round"
      />
    </svg>
  );
}

export default function Wordmark() {
  return (
    <span className="brand-word" role="img" aria-label="ToonAmora">
      <span className="brand-letter brand-letter-t" aria-hidden="true">T</span>
      <BrandEye side="left" />
      <BrandEye side="right" />
      <span className="brand-letter brand-letter-n" aria-hidden="true">n</span>
      <span className="brand-amora" aria-hidden="true">Amora</span>
    </span>
  );
}
