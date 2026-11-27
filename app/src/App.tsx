// 앱 뼈대: 왼쪽 사이드바와 화면 전환(라우팅)

import { Navigate, Route, Routes } from "react-router-dom";
import Sidebar from "./components/Sidebar";
import AddAgentPage from "./pages/AddAgentPage";
import DashboardPage from "./pages/DashboardPage";
import IntegrationsPage from "./pages/IntegrationsPage";
import NotificationsPage from "./pages/NotificationsPage";
import UsagePage from "./pages/UsagePage";
import TerminalPage from "./pages/TerminalPage";

/** 사이드바와 현재 화면을 나란히 보여준다 */
export default function App() {
  return (
    <div className="app">
      <Sidebar />
      <main className="content">
        <Routes>
          <Route path="/" element={<DashboardPage />} />
          <Route path="/usage" element={<UsagePage />} />
          <Route path="/terminal" element={<TerminalPage />} />
          <Route path="/integrations" element={<IntegrationsPage />} />
          <Route path="/agents/new" element={<AddAgentPage />} />
          <Route path="/notifications" element={<NotificationsPage />} />
          <Route path="*" element={<Navigate to="/" replace />} />
        </Routes>
      </main>
    </div>
  );
}
