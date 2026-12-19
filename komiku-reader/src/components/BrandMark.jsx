/**
 * The ToonAmora app mark: the kawaii crab icon. Transparent padding in the
 * source image is part of the asset, so the CSS sizes the full square.
 */
export default function BrandMark({ className = '', decorative = true }) {
  return (
    <img
      src="/toonamora-mark-512.webp"
      alt={decorative ? '' : 'ToonAmora'}
      className={className}
      aria-hidden={decorative ? 'true' : undefined}
      draggable="false"
      decoding="async"
    />
  );
}
