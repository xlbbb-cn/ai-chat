import React from "react";
import ReactDOM from "react-dom/client";
import App from "./App";
import { RootBoundary } from "./components/RootBoundary";
import { I18nProvider } from "./i18n";
// Release builds only: suppresses the webview's own browser context menu
// (`src/utils/contextMenu.ts`; Windows is switched off in Rust instead).
import "./utils/contextMenu";

// Startup timing anchor: everything before this line (HTML parse, module
// fetch) is excluded. The deltas between this and the `[startup]` marks in
// App.tsx isolate JS parse/execute + React mount from the IPC round trips.
performance.mark("boot:main-entry");

ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
  <React.StrictMode>
    <I18nProvider>
      {/* Outside `App`, inside the provider: an error `App` cannot catch (its
          own render, an effect) would otherwise unmount the root and blank the
          window with nothing to read. See `components/RootBoundary.tsx`. */}
      <RootBoundary>
        <App />
      </RootBoundary>
    </I18nProvider>
  </React.StrictMode>,
);
