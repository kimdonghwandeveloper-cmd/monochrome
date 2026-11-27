// 사이드바: 화면 이동 메뉴와 데몬 연결 상태

import { NavLink } from "react-router-dom";
import { useConnectionState } from "../daemon";

/** 메뉴 항목 (주소, 이름) */
const MENU: { to: string; label: string }[] = [
  { to: "/", label: "작업 현황" },
  { to: "/terminal", label: "터미널" },
  { to: "/usage", label: "사용량·한도" },
  { to: "/integrations", label: "연동" },
  { to: "/agents/new", label: "에이전트 추가" },
  { to: "/notifications", label: "알림" },
];

/** 왼쪽 메뉴와 맨 아래 연결 상태 표시 */
export default function Sidebar() {
  return (
    <nav className="sidebar" aria-label="주 메뉴">
      <div className="brand">Monochrome</div>
      <ul className="menu">
        {MENU.map((item) => (
          <li key={item.to}>
            <NavLink to={item.to} end className={({ isActive }) => (isActive ? "menu-item active" : "menu-item")}>
              {item.label}
            </NavLink>
          </li>
        ))}
      </ul>
      <ConnectionBadge />
    </nav>
  );
}

/** 데몬 연결 상태를 점과 글자로 보여준다 */
function ConnectionBadge() {
  const state = useConnectionState();
  const label =
    state.status === "connected"
      ? `데몬 연결됨 (v${state.version})`
      : state.status === "connecting"
        ? "데몬 연결 중…"
        : "데몬 연결 안 됨";
  return (
    <div className="connection" title={state.status === "disconnected" ? state.reason : undefined}>
      <span className={`dot dot-${state.status}`} aria-hidden="true" />
      {label}
    </div>
  );
}
