import { useEffect, useState } from "react";
import { daemon, useConnectionState } from "../daemon";
import type { Agent } from "../shared/Agent";
import type { AgentEvent } from "../shared/AgentEvent";
import { applyCardEvent, emptyCardState, highestUsage, statusLabel } from "./agentCardState";
import AgentExecutionControls from "./AgentExecutionControls";
import { Link } from "react-router-dom";

/** 저장 기록을 읽는 동안 받은 이벤트를 재생해 누락 없이 카드 한 개를 표시한다. */
export default function AgentCard({
  agent,
  onStatus,
}: {
  agent: Agent;
  onStatus?: (id: string, status: string | null) => void;
}) {
  const connection = useConnectionState();
  const [state, setState] = useState(emptyCardState);
  const [loaded, setLoaded] = useState(false);
  const [error, setError] = useState("");
  const [now, setNow] = useState(Date.now);
  useEffect(() => {
    const timer = setInterval(() => setNow(Date.now()), 1000);
    return () => clearInterval(timer);
  }, []);
  useEffect(() => {
    if (connection.status !== "connected") return;
    let cancelled = false;
    let ready = false;
    const buffered: AgentEvent[] = [];
    setLoaded(false);
    setError("");
    const unsubscribe = daemon.subscribeEvents((event) => {
      if (event.kind !== "agent_event" || event.event.agent_id !== agent.id) return;
      if (!ready) buffered.push(event.event);
      else setState((old) => applyCardEvent(old, event.event));
    });
    void daemon
      .request({ method: "agent_history", agent_id: agent.id })
      .then((body) => {
        if (cancelled) return;
        if (body.kind !== "history") throw new Error("에이전트 기록 응답을 확인할 수 없습니다.");
        const seen = new Set(body.events.map((event) => JSON.stringify(event)));
        const history = body.events.reduce(applyCardEvent, emptyCardState());
        const snapshot = { ...history, usage: body.usage };
        setState(buffered.filter((event) => !seen.has(JSON.stringify(event))).reduce(applyCardEvent, snapshot));
        ready = true;
        setLoaded(true);
      })
      .catch((cause: unknown) => {
        if (!cancelled) setError(String(cause));
      });
    return () => {
      cancelled = true;
      unsubscribe();
    };
  }, [agent.id, connection.status]);
  const connected = connection.status === "connected";
  const usage = highestUsage(state.usage, now);
  const unavailable =
    agent.config.kind === "custom" || (agent.config.kind === "codex" && agent.config.settings.codex_exec);
  const label = !connected ? "연결 끊김" : error ? "조회 실패" : !loaded ? "불러오는 중" : statusLabel(state.status);
  useEffect(() => {
    onStatus?.(agent.id, connected && loaded && !error ? state.status : null);
  }, [agent.id, connected, loaded, error, state.status, onStatus]);
  return (
    <article className="card agent-card" id={`agent-${agent.id}`} aria-label={`${agent.config.name} 상태`}>
      <div className="agent-card-header">
        <div className="agent-heading">
          {agent.icon ? (
            <img className="agent-icon" src={agent.icon} alt="" />
          ) : (
            <span className="agent-icon initials" aria-hidden="true">
              {agent.config.name.slice(0, 2).toUpperCase()}
            </span>
          )}
          <div className="agent-identity">
            <h2 title={agent.config.name}>{agent.config.name}</h2>
            <p className="muted">{agent.config.settings.role || "역할 미지정"}</p>
          </div>
        </div>
        <span className={`tag agent-status ${connected && loaded && !error ? `status-${state.status}` : ""}`}>
          {label}
        </span>
      </div>
      {error ? (
        <p className="error" role="alert">
          {error}
        </p>
      ) : loaded ? (
        <div className="agent-work">
          <p className="agent-task" title={state.task}>
            {state.task}
          </p>
          <p className="muted agent-stage" title={state.stage}>
            {state.stage}
          </p>
        </div>
      ) : (
        <p className="muted agent-work">{connected ? "실행 기록을 불러오는 중…" : "데몬 연결을 기다립니다."}</p>
      )}
      <div className="agent-limit">
        {agent.config.kind === "ollama" ? (
          <p className="muted">로컬 · 한도 없음</p>
        ) : unavailable ? (
          <p className="muted">사용량 출처 없음</p>
        ) : !loaded || error ? (
          <p className="muted">사용량 확인 전</p>
        ) : usage ? (
          <>
            <div className="agent-limit-label">
              <span>{usage.label}</span>
              <strong>{usage.used_percent.toFixed(1)}% 사용</strong>
            </div>
            <meter
              min={0}
              max={100}
              low={80}
              high={95}
              optimum={0}
              value={Math.min(100, usage.used_percent)}
              aria-label={`${usage.label} 사용률`}
            />
            <p className="muted usage-note">가장 높은 한도 창 · 마지막 수집값{!connected ? " · 연결 끊김" : ""}</p>
            <p className="muted usage-note">
              {usage.resets_at_ms !== null
                ? `${usage.resets_at_ms <= now ? "초기화 시각 지남" : "초기화"} · ${new Date(usage.resets_at_ms).toLocaleString()}`
                : "초기화 시각 미확인"}
            </p>
          </>
        ) : (
          <p className="muted">사용량 확인 전</p>
        )}
      </div>
      {Object.keys(state.approvals).length > 0 && (
        <p>
          <a href="#approval-queue">승인 대기열에서 처리 · {Object.keys(state.approvals).length}건</a>
        </p>
      )}
      <AgentExecutionControls agent={agent} status={state.status} ready={connected && loaded && !error} />
      <Link to={`/terminal?agent=${encodeURIComponent(agent.id)}`}>터미널 열기</Link>
    </article>
  );
}
