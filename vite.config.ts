import { defineConfig, type Plugin } from "vite";
import react from "@vitejs/plugin-react";

// @ts-expect-error process is a nodejs global
const host = process.env.TAURI_DEV_HOST;

/**
 * KaTeX's stylesheet declares every face three times: woff2, woff and ttf
 * (`src:url(...woff2) format("woff2"),url(...woff) format("woff"),url(...ttf)
 * format("truetype")`). Every webview this app runs in has decoded woff2 for
 * years — WebKitGTK since 2.20, WebView2 always — so the two fallbacks are
 * 817 kB of dead weight in the bundle (~40 files: 303 kB woff + 514 kB ttf).
 *
 * The transform runs before Vite's CSS pipeline sees the file, so the stripped
 * sources are never resolved as assets and never emitted.
 */
function katexWoff2Only(): Plugin {
  return {
    name: "katex-woff2-only",
    enforce: "pre",
    transform(code, id) {
      if (!id.includes("katex") || !id.includes(".css")) return null;
      const stripped = code.replace(
        /,\s*url\([^)]*\.(?:woff|ttf)\)\s*format\(\s*["'](?:woff|truetype)["']\s*\)/gi,
        "",
      );
      return stripped === code ? null : { code: stripped, map: null };
    },
  };
}

// https://vite.dev/config/
export default defineConfig(async () => ({
  plugins: [react(), katexWoff2Only()],

  resolve: {
    alias: [
      /*
       * KaTeX ships the same API twice: `dist/katex.mjs` (ESM) and
       * `dist/katex.js` (CJS). Two importers reach it — this app's math rule
       * (`import("katex")` in `src/utils/markdownMath.ts`) and Mermaid's own
       * math support — and they resolved to different builds, so the bundle
       * carried two ~260 kB copies. Pinning the bare specifier to the ESM file
       * collapses them into one chunk. Exact match only: `katex/dist/*.css`
       * imports must keep resolving to the real files.
       */
      { find: /^katex$/, replacement: "katex/dist/katex.mjs" },
    ],
  },

  // Three entry points: the app, the desktop notification card window
  // (`notify.html` → `src/notify.tsx`, see `src-tauri/src/notify.rs`) and the
  // plugin manager window (`plugin-manager.html` → `src/plugin-manager.tsx`,
  // see `src-tauri/src/plugins/manager.rs`). Without the explicit input list
  // rollup would only see `index.html`.
  build: {
    rollupOptions: {
      input: {
        main: "index.html",
        notify: "notify.html",
        "plugin-manager": "plugin-manager.html",
      },
      output: {
        /*
         * Rollup names a shared chunk after the first module that landed in it,
         * which is how the React runtime ended up in `contextMenu-*.js` and the
         * i18n dictionaries + icon definitions in `index-*.js` — names that
         * describe nothing. The two vendor groups below are the ones with a
         * stable identity: the runtime and the icon set. Everything else stays
         * rollup's call (splitting app code by hand only moves bytes around,
         * since the whole static graph loads before the entry runs).
         */
        manualChunks(id: string) {
          if (!id.includes("node_modules")) return undefined;
          if (id.includes("@fortawesome")) return "icons";
          if (/[\\/]node_modules[\\/](react|react-dom|scheduler)[\\/]/.test(id)) {
            return "react";
          }
          return undefined;
        },
      },
    },
  },

  // Vite options tailored for Tauri development and only applied in `tauri dev` or `tauri build`
  //
  // 1. prevent Vite from obscuring rust errors
  clearScreen: false,
  // 2. tauri expects a fixed port, fail if that port is not available
  server: {
    port: 1420,
    strictPort: true,
    // Bind both families. `host: false` left Vite on `[::1]:1420` only, while
    // the WebKitGTK webview resolves `localhost` (the `devUrl`) to `127.0.0.1`
    // and never falls back — the window then shows "Could not connect to
    // localhost: Connection refused" with nothing wrong in the app itself.
    // `::` is dual-stack here (`net.ipv6.bindv6only=0`), so IPv4 stays served.
    host: host || "::",
    hmr: host
      ? {
          protocol: "ws",
          host,
          port: 1421,
        }
      : undefined,
    watch: {
      // 3. tell Vite to ignore watching `src-tauri`
      ignored: ["**/src-tauri/**", "**/.data/**"],
    },
  },
}));
