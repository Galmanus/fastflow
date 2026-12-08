import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";

const page = (name) => new URL(`./${name}.html`, import.meta.url).pathname;

// Fixture mode is the default until the node endpoints land (Task 7 step 2).
export default defineConfig({
  plugins: [react()],
  base: process.env.VITE_BASE || "/",
  // Two pages: the game, and the one for builders.
  build: { outDir: "dist", emptyOutDir: true, rollupOptions: { input: { main: page("index"), build: page("build") } } },
  // falcon-wasm/pkg lives next to app/, one level up.
  server: { fs: { allow: [".."] } },
});
