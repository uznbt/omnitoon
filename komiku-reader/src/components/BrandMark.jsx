/**
 * The Omnitoon mark: a speech balloon shaped as an O. The ring reads as the
 * initial, the tail marks it as a comic balloon rather than a letter.
 */
export default function BrandMark({ className = '', decorative = true }) {
  return (
    <svg
      viewBox="182 213 660 660"
      className={className}
      aria-hidden={decorative ? 'true' : undefined}
      role={decorative ? undefined : 'img'}
      focusable="false"
    >
      {!decorative && <title>Omnitoon</title>}
      <circle cx="512" cy="512" r="221" fill="none" stroke="var(--ui-accent)" strokeWidth="130" />
      <path
        d="M 474.5 749.0 L 277.2 860.2 L 306.3 635.6 Z"
        fill="var(--ui-accent)"
        stroke="var(--ui-accent)"
        strokeWidth="20"
        strokeLinejoin="round"
      />
    </svg>
  );
}
