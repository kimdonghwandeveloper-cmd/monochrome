// 작업 현황 화면: 에이전트 카드와 작업 보드가 들어갈 자리. 지금은 데몬 정보와 에이전트 목록을 보여준다

import Page, { Placeholder } from "../components/Page";
import { useDaemonRequest } from "../daemon";

/** 데몬 정보와 등록된 에이전트 수를 보여준다 */
export default function DashboardPage() {
  const info = useDaemonRequest({ method: "daemon_info" }, (body) =>
    body.kind === "daemon_info" ? body : undefined,
  );
  const agents = useDaemonRequest({ method: "list_agents" }, (body) =>
    body.kind === "agents" ? body.agents : undefined,
  );

  return (
    <Page title="작업 현황" description="에이전트 상태와 진행 중인 작업을 한눈에 봅니다.">
      <div className="cards">
        <div className="card">
          <h2>데몬</h2>
          {info.error && <p className="error">{info.error}</p>}
          {info.data ? (
            <dl className="facts">
              <dt>버전</dt>
              <dd>{info.data.version}</dd>
              <dt>데이터 폴더</dt>
              <dd className="mono">{info.data.data_dir}</dd>
              <dt>스키마 버전</dt>
              <dd>{info.data.schema_version}</dd>
              <dt>시작 시각</dt>
              <dd>{new Date(info.data.started_at_ms).toLocaleString()}</dd>
            </dl>
          ) : (
            !info.error && <p className="muted">불러오는 중…</p>
          )}
        </div>
        <div className="card">
          <h2>에이전트</h2>
          {agents.error && <p className="error">{agents.error}</p>}
          {agents.data && (agents.data.length === 0 ? <p className="muted">등록된 에이전트가 없습니다.</p> : <p>{agents.data.length}개 등록됨</p>)}
        </div>
      </div>
      <Placeholder phase="Phase 4">에이전트 카드(4-1), 실행 제어(4-2), 활동 로그(4-3), 작업 보드(4-4), 승인 대기열(4-5)</Placeholder>
    </Page>
  );
}
