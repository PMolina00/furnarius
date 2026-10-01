/** @type {import('tailwindcss').Config} */
const token = (name) => `rgb(var(--${name}) / <alpha-value>)`;

export default {
  content: ['./index.html', './src/**/*.{ts,tsx}'],
  theme: {
    extend: {
      colors: {
        canvas: token('canvas'),
        sunken: token('sunken'),
        surface: token('surface'),
        raised: token('raised'),
        console: token('console'),
        line: { DEFAULT: token('line'), soft: token('line-soft') },
        fg: { DEFAULT: token('fg'), 2: token('fg-2') },
        muted: token('muted'),
        accent: { DEFAULT: token('accent'), ink: token('accent-ink') },
        ok: token('ok'),
        info: token('info'),
        warn: token('warn'),
        err: token('err'),
        idle: token('idle'),
      },
      fontFamily: {
        sans: ['Inter', 'system-ui', '-apple-system', '"Segoe UI"', 'Roboto', 'sans-serif'],
        mono: ['"JetBrains Mono"', 'ui-monospace', 'SFMono-Regular', 'Menlo', 'Consolas', 'monospace'],
      },
      borderRadius: {
        field: '6px',
        card: '10px',
        dialog: '14px',
      },
      keyframes: {
        'status-pulse': {
          '0%': { boxShadow: '0 0 0 0 rgb(var(--ok) / 0.55)' },
          '70%, 100%': { boxShadow: '0 0 0 6px rgb(var(--ok) / 0)' },
        },
        'toast-in': {
          from: { opacity: '0', transform: 'translateY(8px)' },
          to: { opacity: '1', transform: 'none' },
        },
      },
      animation: {
        'status-pulse': 'status-pulse 2s ease-out infinite',
        'toast-in': 'toast-in 160ms ease-out',
      },
    },
  },
  plugins: [],
};
