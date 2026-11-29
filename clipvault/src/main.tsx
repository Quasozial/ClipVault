import React from "react";
import ReactDOM from "react-dom/client";
import App from "./App";
import { initApi } from "./api";
import { ErrorScreen } from "./components/ErrorBoundary";
import "./styles.css";

const root = () => ReactDOM.createRoot(document.getElementById("root") as HTMLElement);

initApi()
  .then(() => {
    root().render(
      <React.StrictMode>
        <App />
      </React.StrictMode>,
    );
  })
  .catch((e: unknown) => {
    // Without this the window stays blank until ClipVault is restarted.
    console.error("ClipVault UI could not start", e);
    root().render(<ErrorScreen title="ClipVault could not start." error={e} />);
  });
