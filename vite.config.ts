import { defineConfig } from "vitest/config";
import react from "@vitejs/plugin-react";
import { version } from "./package.json";

/**
 * Two React copies in one bundle crash at the first hook, so the app opens to an empty window (0.4.29). They appear when a dependency is
 * reached through a second folder, e.g. a symlink inside a copied node_modules. `dedupe` prevents it; this check stops the build if it fails to.
 */
const singleReact = () => ({
  name: "deas-single-react",
  generateBundle(this: { getModuleIds(): Iterable<string>; error(message: string): never }) {
    const copies = new Set([...this.getModuleIds()].map(id => id.replace(/^\0/, "").split("?")[0]).filter(id => /\/node_modules\/react(-dom)?\/index\.js$|\/node_modules\/react-dom\/client\.js$/.test(id)));
    for (const file of ["react/index.js", "react-dom/index.js", "react-dom/client.js"]) {
      const found = [...copies].filter(id => id.endsWith(`/node_modules/${file}`));
      if (found.length > 1) this.error(`More than one copy of ${file} in the bundle:\n${found.join("\n")}`);
    }
  },
});

export default defineConfig({
  plugins: [react(), singleReact()],
  resolve: { dedupe: ["react", "react-dom"] },
  define: { __APP_VERSION__: JSON.stringify(version) },
  server: { port: 1420, strictPort: true, host: "127.0.0.1", watch: { ignored: ["**/src-tauri/**", "**/.target/**"] } },
  clearScreen: false,
  test: {
    environment: "jsdom",
    include: ["src/**/*.test.{ts,tsx}"],
    restoreMocks: true,
    // The two MiniMax H3 dial fixtures drive the whole Workbench (graph read, preference writes, dial
    // catalog) and legitimately need more than the 5 s default; under load they were the first to hit it.
    testTimeout: 20_000,
    hookTimeout: 20_000,
  },
});
