// Vite 多页入口（plan §5.7）：quick / main / reminder 三个窗口各自独立打包，
// 悬浮窗不加载主窗口依赖（目标：悬浮窗入口 ≤ 120 KB gzip）。
// root 设为 src，产物路径即 windows/<name>/index.html，与 Rust 侧 WebviewUrl::App 一致。
import { resolve } from "node:path";
import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";

const src = resolve(__dirname, "src");

export default defineConfig({
  root: src,
  publicDir: false,
  plugins: [react()],
  clearScreen: false,
  server: {
    host: "127.0.0.1",
    port: 5173,
    strictPort: true,
  },
  build: {
    outDir: resolve(__dirname, "dist"),
    emptyOutDir: true,
    // WebView2（Chromium）
    target: "chrome105",
    rollupOptions: {
      input: {
        quick: resolve(src, "windows/quick/index.html"),
        main: resolve(src, "windows/main/index.html"),
        reminder: resolve(src, "windows/reminder/index.html"),
      },
    },
  },
});
