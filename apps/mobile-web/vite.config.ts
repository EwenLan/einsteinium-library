import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";

export default defineConfig({
  base: "/m/",
  plugins: [react()],
  server: {
    host: true,
    port: 5174,
    proxy: {
      // 保持原始 Host/Origin，后端会校验同源写请求。
      "/api": {
        target: "http://127.0.0.1:8787",
        changeOrigin: false,
      },
    },
  },
  build: {
    outDir: "dist",
    emptyOutDir: true,
  },
});
