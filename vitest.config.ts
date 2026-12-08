/**
 * Unit tests for the DOM-free modules under `src/`.
 *
 * Deliberately separate from `vite.config.ts`: that config carries the React and
 * KaTeX plugins, which nothing here needs and which would make a test run pay
 * for the app's build pipeline. Everything covered from here is pure by design
 * (lookup tables, string/pacing rules, DB-row conversion), so `environment:
 * "node"` is enough — the panels and `App.tsx` are not covered yet.
 */
import { defineConfig } from "vitest/config";

export default defineConfig({
  test: {
    environment: "node",
    include: ["src/**/*.test.ts"],
  },
});
