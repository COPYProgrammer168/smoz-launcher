export default function LogoMark({ className }: { className?: string }) {
  return (
    <svg viewBox="0 0 40 40" className={className} aria-hidden="true" fill="none">
      <defs>
        <linearGradient id="smoz-logo-gradient" x1="2" y1="2" x2="38" y2="38">
          <stop offset="0%" stopColor="#FDC753" />
          <stop offset="100%" stopColor="#F0605A" />
        </linearGradient>
      </defs>
      <path
        d="M20 2.5 36.5 11.5v17L20 37.5 3.5 28.5v-17Z"
        stroke="url(#smoz-logo-gradient)"
        strokeWidth="1.4"
      />
      <path
        d="M26.5 14.5h-10.2a3.2 3.2 0 0 0 0 6.4h7.4a3.2 3.2 0 0 1 0 6.4H13.5"
        stroke="url(#smoz-logo-gradient)"
        strokeWidth="2.6"
        strokeLinecap="square"
      />
      <circle cx="20" cy="20.5" r="1" fill="#FDC753" />
    </svg>
  );
}
