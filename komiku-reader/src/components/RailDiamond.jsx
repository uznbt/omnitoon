// Drawn as a real SVG diamond instead of a rotated bordered box: the rotation
// rasterises one pair of edges heavier than the other and reads as lopsided.
const DIAMOND = 'M16 0 32 16 16 32 0 16Z';

export default function RailDiamond() {
  return (
    <svg
      className="rail-diamond"
      viewBox="0 0 32 32"
      aria-hidden="true"
      focusable="false"
    >
      <path d={DIAMOND} />
    </svg>
  );
}
