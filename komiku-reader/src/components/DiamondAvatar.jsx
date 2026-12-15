// Diamond-shaped account marks, matching the diamonds used by the side rail.
// Drawn as an SVG instead of a rotated box so both edge pairs stay even.
const DIAMOND = 'M16 0 32 16 16 32 0 16Z';

export default function DiamondAvatar({ className = '', tone = 'soft', children }) {
  return (
    <span
      className={`avatar-diamond${tone === 'solid' ? ' is-solid' : ''} ${className}`.trim()}
      aria-hidden="true"
    >
      <svg className="avatar-diamond-shape" viewBox="0 0 32 32" focusable="false">
        <path d={DIAMOND} />
      </svg>
      <span className="avatar-diamond-body">{children}</span>
    </span>
  );
}
