import { useId } from "react";

/** The Split Brain mark: two hemispheres, one solid and one outlined. */
export function LogoMark({ size = 28 }: { size?: number }) {
  const id = useId();
  return (
    <svg className="logo-mark" width={size} height={size} viewBox="0 0 64 64" aria-hidden="true">
      <defs>
        <linearGradient id={id} x1="0" y1="0" x2="1" y2="1">
          <stop offset="0" stopColor="#8b5cf6" />
          <stop offset="1" stopColor="#3b82f6" />
        </linearGradient>
      </defs>
      <path d="M31 8C19 8 10 17 10 29c0 8 4 14 10 17v10h11z" fill={`url(#${id})`} />
      <path d="M33 8c12 0 21 9 21 21 0 8-4 14-10 17v10H33z" fill="none" stroke={`url(#${id})`} strokeWidth="3.5" strokeLinejoin="round" />
    </svg>
  );
}

export function Logo() {
  return (
    <span className="logo">
      <LogoMark />
      <span className="logo-text">
        Split<span>Brain</span>
      </span>
    </span>
  );
}
