import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";

// Tauri expects a fixed port and must not be confused by its own output directory.
export default defineConfig({
  plugins: [react()],
  clearScreen: false,
  server: {
    // Bind IPv4 explicitly. Vite's default resolves to ::1 on this machine, and
    // WebView2 asks for 127.0.0.1 first, which then refuses the connection and the
    // window comes up blank.
    host: "127.0.0.1",
    port: 1420,
    strictPort: true,
    watch: { ignored: ["**/src-tauri/**"] },
  },
  build: {
    target: "chrome110",
    sourcemap: false,
    // `npm run clean` removes the previous bundle with git, which works everywhere.
    // Vite's own emptying deletes ~90 hashed files in one call and some sandboxes
    // treat that as a bulk delete worth stopping.
    emptyOutDir: false,
  },
});
