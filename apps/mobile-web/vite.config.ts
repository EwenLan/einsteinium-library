import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";

// 后端现在是单端口 HTTPS（默认 8443）。开发时用 ELIB_DEV_API 覆盖，
// 例如把 enable_https 关掉后：ELIB_DEV_API=http://127.0.0.1:8787 pnpm dev
const apiTarget = process.env.ELIB_DEV_API ?? "https://127.0.0.1:8443";

export default defineConfig({
  base: "/m/",
  plugins: [react()],
  server: {
    host: true,
    port: 5174,
    proxy: {
      // 保持原始 Host/Origin，后端会校验同源写请求；自签证书用 secure:false 放行。
      "/api": {
        target: apiTarget,
        changeOrigin: false,
        secure: false,
      },
    },
  },
  build: {
    outDir: "dist",
    emptyOutDir: true,
  },
});
