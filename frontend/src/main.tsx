import React from "react";
import ReactDOM from "react-dom/client";
import App from "./App";
import Toolbar from "./Toolbar";
import "./styles.css";

// The launcher and the in-game toolbar share one bundle; the toolbar window
// is opened at index.html#toolbar.
const toolbar = window.location.hash === "#toolbar";
if (toolbar) document.body.classList.add("toolbar-window");

ReactDOM.createRoot(document.getElementById("root")!).render(
  <React.StrictMode>{toolbar ? <Toolbar /> : <App />}</React.StrictMode>,
);
