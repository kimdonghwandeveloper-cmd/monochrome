// 화면 진입점: React 앱을 #root에 붙인다

import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { HashRouter } from "react-router-dom";
import App from "./App";
import "./styles.css";

createRoot(document.getElementById("root")!).render(
  <StrictMode>
    {/* Tauri는 파일로 화면을 띄우므로 주소 경로 대신 # 경로를 쓴다 */}
    <HashRouter>
      <App />
    </HashRouter>
  </StrictMode>,
);
