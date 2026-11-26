// Vite 설정: Tauri 개발 서버는 1420 포트 고정, 빌드 결과는 dist/
import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";

export default defineConfig({
  plugins: [react()],
  clearScreen: false,
  server: {
    port: 1420,
    strictPort: true,
    // Rust 빌드 폴더를 감시하지 않아 불필요한 새로고침을 막는다
    watch: { ignored: ["**/src-tauri/**"] },
  },
  build: { outDir: "dist", target: "es2022" },
});
