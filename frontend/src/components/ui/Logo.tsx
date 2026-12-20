/** BackAxis mark, drawn with the active accent color (used in Settings › About). */
export function Logo({ size = 22 }: { size?: number }) {
  return (
    <svg width={size} height={size} viewBox="0 0 64 64" aria-hidden>
      <rect width="64" height="64" rx="12" fill="var(--accent)" />
      <path d="M16 14v34h34" fill="none" stroke="var(--accent-contrast)" strokeOpacity=".5" strokeWidth="4" strokeLinecap="round" strokeLinejoin="round" />
      <path d="M21 41l8-9 6 5 12-15" fill="none" stroke="var(--accent-contrast)" strokeWidth="5" strokeLinecap="round" strokeLinejoin="round" />
    </svg>
  );
}
