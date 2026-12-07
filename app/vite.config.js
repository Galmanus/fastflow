import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";

// Fixture mode is the default until the node endpoints land (Task 7 step 2).
export default defineConfig({
  plugins: [react()],
  base: process.env.VITE_BASE || "/",
  build: { outDir: "dist", emptyOutDir: true },
  // falcon-wasm/pkg lives next to app/, one level up.
  server: { fs: { allow: [".."] } },
});
