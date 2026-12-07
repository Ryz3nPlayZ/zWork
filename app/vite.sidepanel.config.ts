import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";

// Builds the Chrome side panel into the extension folder the app ships.
export default defineConfig({
  plugins: [react()],
  base: "./",
  // The panel needs none of public/ (logos, icon previews).
  publicDir: false,
  build: {
    target: "es2021",
    outDir: "src-tauri/extension/panel",
    emptyOutDir: true,
    rollupOptions: { input: "sidepanel.html" },
  },
});
