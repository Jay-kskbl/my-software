// Tailwind 只引用语义 token（值是 CSS 变量，见 src/design/tokens.css），
// 切换夜野 / 昼野只改 data-theme，不触发 React 重渲染（plan §5.7）。
/** @type {import('tailwindcss').Config} */
export default {
  content: ["./src/**/*.{html,ts,tsx}"],
  theme: {
    extend: {
      colors: {
        "bg-0": "var(--bg-0)",
        "bg-1": "var(--bg-1)",
        "bg-2": "var(--bg-2)",
        card: "var(--card)",
        "card-2": "var(--card-2)",
        "card-3": "var(--card-3)",
        line: "var(--line)",
        "line-2": "var(--line-2)",
        "ink-1": "var(--ink-1)",
        "ink-2": "var(--ink-2)",
        "ink-3": "var(--ink-3)",
        accent: "var(--accent)",
        "accent-ink": "var(--accent-ink)",
        "accent-soft": "var(--accent-soft)",
        grass: "var(--grass)",
        "grass-soft": "var(--grass-soft)",
        moon: "var(--moon)",
        rose: "var(--rose)",
        "rose-soft": "var(--rose-soft)",
        "star-3": "var(--star-3)",
      },
      fontFamily: {
        ui: "var(--font-ui)",
        body: "var(--font-body)",
        disp: "var(--font-disp)",
      },
      borderRadius: {
        card: "14px",
        bar: "28px",
      },
      boxShadow: {
        card: "var(--shadow)",
      },
      transitionTimingFunction: {
        xingye: "cubic-bezier(.2,.8,.2,1)",
      },
    },
  },
  plugins: [],
};
