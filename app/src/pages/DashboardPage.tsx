import { useEffect, useState } from "react";
import { useCallback } from "react";
import { Link } from "react-router-dom";
import Page from "../components/Page";
import AgentCard from "../components/AgentCard";
import ActivityLog from "../components/ActivityLog";
import TaskBoard from "../components/TaskBoard";
import ApprovalQueue from "../components/ApprovalQueue";
import { daemon, useConnectionState } from "../daemon";
import type { Agent } from "../shared/Agent";

/** 등록된 에이전트의 실제 작업·실행 상태·한도를 카드로 보여준다. */
export default function DashboardPage() {
  const connection = useConnectionState();
  const [agents, setAgents] = useState<Agent[]>([]);
  const [loaded, setLoaded] = useState(false);
  const [error, setError] = useState("");
  const [statuses, setStatuses] = useState<Record<string, string | null>>({});
  const [pausing, setPausing] = useState(false);
  const [pauseError, setPauseError] = useState("");
  /** 카드가 보고한 실제 실행 상태를 모아 전체 일시정지 대상을 정한다. */
  const trackStatus = useCallback((id: string, status: string | null) => {
    setStatuses((old) => (old[id] === status ? old : { ...old, [id]: status }));
  }, []);
  const active = agents.filter((agent) => ["starting", "running", "waiting"].includes(statuses[agent.id] ?? ""));
  /** 현재 실행 중인 카드만 일시정지하고 일부 실패도 이름과 함께 보고한다. */
  async function pauseAll() {
    setPausing(true);
    setPauseError("");
    const results = await Promise.allSettled(
      active.map((agent) => daemon.request({ method: "pause_agent", agent_id: agent.id })),
    );
    setPauseError(
      results
        .flatMap((result, index) =>
          result.status === "rejected" ? [`${active[index].config.name}: ${String(result.reason)}`] : [],
        )
        .join(" · "),
    );
    setPausing(false);
  }
  useEffect(() => {
    if (connection.status !== "connected") return;
    let cancelled = false;
    let revision = 0;
    /** 목록 변경과 재연결 때 최신 설정을 읽고 오래된 응답은 버린다. */
    async function refresh() {
      const requestRevision = ++revision;
      try {
        const body = await daemon.request({ method: "list_integrations" });
        if (cancelled || requestRevision !== revision) return;
        if (body.kind !== "integrations") throw new Error("에이전트 목록 응답을 확인할 수 없습니다.");
        setAgents(body.agents);
        setLoaded(true);
        setError("");
      } catch (cause) {
        if (!cancelled && requestRevision === revision) setError(String(cause));
      }
    }
    const unsubscribe = daemon.subscribeEvents((event) => {
      if (event.kind === "agents_changed") void refresh();
    });
    void refresh();
    return () => {
      cancelled = true;
      unsubscribe();
    };
  }, [connection.status]);
  return (
    <Page title="작업 현황" description="에이전트 상태와 현재 작업, 가장 높은 한도 창의 사용률을 확인합니다.">
      <div className="dashboard-summary">
        <span className="muted">{loaded ? `연결된 에이전트 ${agents.length}개` : "에이전트 목록 확인 중"}</span>
        <div className="actions">
          <button
            disabled={pausing || connection.status !== "connected" || !active.length}
            onClick={() => void pauseAll()}
          >
            {pausing ? "전체 일시정지 처리 중…" : "전체 일시정지"}
          </button>
          <Link to="/agents/new">+ 에이전트 추가</Link>
        </div>
      </div>
      {connection.status !== "connected" && (
        <p className="warning" role="status">
          데몬 연결을 기다립니다. 표시된 기록은 최신 상태가 아닐 수 있습니다.
        </p>
      )}
      {error && (
        <p className="error" role="alert">
          {error}
        </p>
      )}
      {pauseError && (
        <p className="error" role="alert">
          전체 일시정지 일부 실패 · {pauseError}
        </p>
      )}
      {!loaded && !error && <p className="muted">불러오는 중…</p>}
      {loaded && <ApprovalQueue agents={agents} />}
      {loaded && (
        <div className="cards agent-cards">
          {agents.map((agent) => (
            <AgentCard key={agent.id} agent={agent} onStatus={trackStatus} />
          ))}
          <Link className="agent-add-card" to="/agents/new">
            <strong>+ 에이전트 추가</strong>
            <span className="muted">
              {agents.length ? "설치된 CLI를 연결합니다" : "첫 에이전트를 연결해 작업을 시작하세요"}
            </span>
          </Link>
        </div>
      )}
      {loaded && <TaskBoard agents={agents} agentStatuses={statuses} />}
      {loaded && <ActivityLog agents={agents} />}
    </Page>
  );
}
