import React from "react";
import ReactDOM from "react-dom/client";
import "../index.css";
import { initTheme } from "../lib/theme";
import { Panel } from "./Panel";

initTheme();

ReactDOM.createRoot(document.getElementById("root")!).render(
  <React.StrictMode>
    <Panel />
  </React.StrictMode>,
);
