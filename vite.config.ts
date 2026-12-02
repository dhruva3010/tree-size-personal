import { svelte } from "@sveltejs/vite-plugin-svelte";
import { defineConfig } from "vite";

// The port is fixed because the Tauri window is told to load exactly this
// address during development.
export default defineConfig({
  plugins: [svelte()],
  clearScreen: false,
  server: { port: 1420, strictPort: true },
  build: { target: "es2022" },
});
