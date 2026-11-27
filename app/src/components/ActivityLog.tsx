import { useEffect, useMemo, useState } from "react";
import { daemon, useConnectionState } from "../daemon";
import type { Agent } from "../shared/Agent";
import type { ActivityEntry } from "../shared/ActivityEntry";
import { ACTIVITY_LIMIT, activityRow, liveActivity, matchesRow, mergeActivities } from "./activityLogState";
import type { ActivityFilter } from "./activityLogState";

/** 여러 세션의 최근 활동을 읽고 파일·셸·오류 필터와 실시간 갱신을 제공한다. */
export default function ActivityLog({ agents }: { agents: Agent[] }) {
  const connection = useConnectionState();
  const [entries, setEntries] = useState<ActivityEntry[]>([]);
  const [filter, setFilter] = useState<ActivityFilter>("all");
  const [agentId, setAgentId] = useState("");
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState("");
  const [revision, setRevision] = useState(0);
  useEffect(() => {
    if (connection.status !== "connected") return;
    let cancelled = false;
    let ready = false;
    let buffered: ActivityEntry[] = [];
    setLoading(true);
    setError("");
    const unsubscribe = daemon.subscribeEvents((event) => {
      if (event.kind === "agents_changed") {
        setRevision((old) => old + 1);
        return;
      }
      if (event.kind !== "agent_event") return;
      const entry = liveActivity(event.record_id, event.event);
      if (!entry) return;
      if (!ready) buffered = mergeActivities(buffered, [entry]);
      else setEntries((old) => mergeActivities(old, [entry]));
    });
    void daemon
      .request({ method: "activity_history" })
      .then((body) => {
        if (cancelled) return;
        if (body.kind !== "activity") throw new Error("활동 기록 응답을 확인할 수 없습니다.");
        setEntries(mergeActivities(body.entries, buffered));
        ready = true;
        setLoading(false);
      })
      .catch((cause: unknown) => {
        if (cancelled) return;
        setEntries((old) => mergeActivities(old, buffered));
        setError(String(cause));
        ready = true;
        setLoading(false);
      });
    // 수신 지연으로 빠진 이벤트도 모델 호출 없이 저장된 기록에서 복구한다.
    const timer = setInterval(() => {
      if (ready) setRevision((old) => old + 1);
    }, 15_000);
    return () => {
      cancelled = true;
      unsubscribe();
      clearInterval(timer);
    };
  }, [connection.status, revision]);
  const selectedAgent = agents.some((agent) => agent.id === agentId) ? agentId : "";
  // 행 변환은 도구 JSON을 해석하므로 항목이 바뀔 때만 한 번 계산해 필터와 표시에 함께 쓴다.
  const rows = useMemo(() => entries.map((entry) => ({ entry, row: activityRow(entry) })), [entries]);
  const visible = rows.filter(({ entry, row }) => matchesRow(entry, row, filter, selectedAgent));
  const agentNames = useMemo(() => new Map(agents.map((agent) => [agent.id, agent.config.name])), [agents]);
  return (
    <section className="card activity-log" aria-labelledby="activity-title">
      <div className="activity-heading">
        <div>
          <h2 id="activity-title">실시간 활동 로그</h2>
          <p className="muted">
            모든 세션의 최근 {ACTIVITY_LIMIT}건 · 최신순 · 파일 작업은 도구가 보고한 상태로 표시합니다.
          </p>
        </div>
        <button disabled={connection.status !== "connected" || loading} onClick={() => setRevision((old) => old + 1)}>
          활동 새로고침
        </button>
      </div>
      <div className="activity-filters">
        <div className="actions" role="group" aria-label="활동 종류">
          {(
            [
              ["all", "전체"],
              ["file", "파일 변경"],
              ["shell", "셸 명령"],
              ["error", "오류"],
            ] as const
          ).map(([value, label]) => (
            <button key={value} aria-pressed={filter === value} onClick={() => setFilter(value)}>
              {label}
            </button>
          ))}
        </div>
        <label>
          에이전트
          <select value={selectedAgent} onChange={(event) => setAgentId(event.target.value)}>
            <option value="">전체 에이전트</option>
            {agents.map((agent) => (
              <option key={agent.id} value={agent.id}>
                {agent.config.name}
              </option>
            ))}
          </select>
        </label>
      </div>
      {connection.status !== "connected" && (
        <p className="warning" role="status">
          연결 끊김 · 표시된 활동은 마지막 수신 기록입니다.
        </p>
      )}
      {error && (
        <p className="error" role="alert">
          활동 조회 실패 · {error}
        </p>
      )}
      {loading && (
        <p className="muted" role="status">
          활동을 불러오는 중…
        </p>
      )}
      <p className="muted activity-count">
        {visible.length}건 표시 / 최근 {entries.length}건
      </p>
      <div className="activity-list" aria-label="활동 기록">
        {visible.map(({ entry, row }) => {
          const at = new Date(entry.event.at_ms);
          const agentName = agentNames.get(entry.event.agent_id) ?? entry.event.agent_id;
          return (
            <details className={`activity-entry${row.failed ? " activity-failed" : ""}`} key={entry.id}>
              <summary>
                <time dateTime={at.toISOString()} title={at.toLocaleString()}>
                  {at.toLocaleTimeString()}
                </time>
                <span className="activity-agent" title={agentName}>
                  {agentName}
                </span>
                <span className={`tag activity-${row.category}`}>{row.phase}</span>
                <span className="activity-title">{row.title}</span>
              </summary>
              <div className="activity-detail">
                <p className="muted">
                  세션 {entry.event.session_id} · 기록 #{entry.id}
                </p>
                <pre>{row.detail || "추가 상세 없음"}</pre>
                {entry.truncated && (
                  <p className="warning">긴 본문은 최대 8 KiB까지 표시합니다. 원본 기록은 보존됩니다.</p>
                )}
              </div>
            </details>
          );
        })}
        {!visible.length && !loading && !error && (
          <p className="muted activity-empty">
            {entries.length ? "선택한 조건에 맞는 활동이 없습니다." : "아직 기록된 활동이 없습니다."}
          </p>
        )}
      </div>
    </section>
  );
}
