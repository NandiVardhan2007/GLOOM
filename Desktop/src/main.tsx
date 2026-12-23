import React from "react";
import ReactDOM from "react-dom/client";
import App from "./App";
import { crashRecovery } from "./crashRecovery";

ReactDOM.createRoot(document.getElementById("root") as HTMLElement, crashRecovery).render(
  <React.StrictMode>
    <App />
  </React.StrictMode>,
);
