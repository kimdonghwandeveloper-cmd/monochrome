import { useEffect, useRef, useState } from "react";
import { daemon, useConnectionState } from "../daemon";
import type { Agent } from "../shared/Agent";
import type { PendingApproval } from "../shared/PendingApproval";
import type { ApprovalDecision } from "../shared/ApprovalDecision";
import { approvalInput, approvalLabel, approvalSummary, orderApprovals } from "./approvalQueueState";

/** 재연결·별도 화면의 응답·실행 종료를 반영한 공통 승인 대기열을 표시한다. */
export default function ApprovalQueue({ agents, agentId }: { agents: Agent[]; agentId?: string }) {
  const connection = useConnectionState();
  const [items, setItems] = useState<PendingApproval[]>([]);
  const [loaded, setLoaded] = useState(false);
  const [error, setError] = useState("");
  const [pending, setPending] = useState<number | null>(null);
  const [filter, setFilter] = useState("");
  const refreshRef = useRef<(() => Promise<void>) | null>(null);
  const acting = useRef(false);
  useEffect(() => {
    setLoaded(false);
    if (connection.status !== "connected") return;
    let cancelled = false;
    let version = 0;
    /** 오래된 조회 응답은 버리고 서버의 미처리 목록으로 교체한다. */
    async function refresh() {
      const current = ++version;
      try {
        const body = await daemon.request({ method: "pending_approvals" });
        if (cancelled || current !== version) return;
        if (body.kind !== "approvals") throw new Error("승인 목록 응답을 확인할 수 없습니다.");
        setItems(orderApprovals(body.approvals));
        setLoaded(true);
        setError("");
      } catch (cause) {
        if (!cancelled && current === version) {
          setError(String(cause));
          setLoaded(false);
        }
      }
    }
    refreshRef.current = refresh;
    const unsubscribe = daemon.subscribeEvents((event) => {
      if (
        event.kind === "agents_changed" ||
        (event.kind === "agent_event" &&
          ["approval", "approval_resolved", "state", "paused", "turn_completed"].includes(event.event.body.type))
      )
        void refresh();
    });
    const timer = setInterval(() => void refresh(), 15_000);
    void refresh();
    return () => {
      cancelled = true;
      refreshRef.current = null;
      unsubscribe();
      clearInterval(timer);
    };
  }, [connection.status]);
  /** 세션 승인 범위를 확인한 요청만 전달하고 실패 시에도 최신 목록을 읽는다. */
  async function resolve(item: PendingApproval, decision: ApprovalDecision) {
    if (acting.current || !loaded || connection.status !== "connected") return;
    if (
      decision === "allow_session" &&
      (!item.session_scope || !window.confirm(`항상 허용 범위:\n${item.session_scope}\n\n이 범위로 허용할까요?`))
    )
      return;
    acting.current = true;
    setPending(item.id);
    setError("");
    let failure = "";
    try {
      await daemon.request({ method: "resolve_queued_approval", approval_id: item.id, decision });
    } catch (cause) {
      failure = String(cause);
    }
    await refreshRef.current?.();
    if (failure) setError(failure);
    acting.current = false;
    setPending(null);
  }
  const scoped = items.filter((item) => !agentId || item.agent_id === agentId);
  const visible = scoped.filter((item) => !filter || item.agent_id === filter);
  const ready = loaded && connection.status === "connected" && pending === null;
  return (
    <section
      className="card approval-queue"
      id={agentId ? `approval-queue-${agentId}` : "approval-queue"}
      aria-label="승인 대기열"
    >
      <div className="approval-queue-heading">
        <h2>
          승인 대기열 <span className="tag">{scoped.length}</span>
        </h2>
        <div className="actions">
          {!agentId && (
            <label>
              에이전트
              <select
                aria-label="승인 에이전트 필터"
                value={filter}
                onChange={(event) => setFilter(event.target.value)}
              >
                <option value="">전체 에이전트</option>
                {agents.map((agent) => (
                  <option key={agent.id} value={agent.id}>
                    {agent.config.name}
                  </option>
                ))}
              </select>
            </label>
          )}
          <button
            disabled={connection.status !== "connected" || pending !== null}
            onClick={() => void refreshRef.current?.()}
          >
            승인 새로고침
          </button>
        </div>
      </div>
      <p className="muted">
        요청 내용을 확인하고 승인 또는 거부하세요. 항상 허용은 표시된 현재 CLI 세션 범위에만 적용됩니다.
      </p>
      {connection.status !== "connected" && (
        <p className="warning" role="status">
          연결 끊김 · 재연결 후 최신 요청에 응답할 수 있습니다.
        </p>
      )}
      {!loaded && connection.status === "connected" && !error && (
        <p className="muted" role="status">
          승인 요청을 불러오는 중…
        </p>
      )}
      {error && (
        <p className="error" role="alert">
          {error}
        </p>
      )}
      {pending !== null && (
        <p className="muted" role="status">
          승인 응답을 전달하는 중…
        </p>
      )}
      {loaded && !visible.length && (
        <p className="muted">
          {scoped.length ? "선택한 에이전트의 승인 요청이 없습니다." : "대기 중인 승인 요청이 없습니다."}
        </p>
      )}
      {visible.map((item) => {
        const agent = agents.find((agent) => agent.id === item.agent_id);
        const input = approvalInput(item.input_json);
        return (
          <article
            className="approval-request"
            key={item.id}
            data-approval-id={item.id}
            aria-label={`${agent?.config.name ?? item.agent_id} ${approvalLabel(item.tool)} 승인`}
          >
            <div className="approval-request-heading">
              <strong>
                {agent?.config.name ?? item.agent_id} · {approvalLabel(item.tool)}
              </strong>
              <time dateTime={new Date(item.created_at_ms).toISOString()}>
                {new Date(item.created_at_ms).toLocaleString()}
              </time>
            </div>
            <p className="muted">작업 폴더: {agent?.config.settings.cwd ?? "확인 불가"}</p>
            {agent?.config.kind === "codex" && (
              <p className="warning">
                샌드박스: {agent.config.settings.sandbox} · 승인은 샌드박스 설정을 변경하지 않습니다. 허용 후에도 접근
                제한으로 실패할 수 있습니다.
              </p>
            )}
            <dl className="approval-target">
              {approvalSummary(item.input_json).map(([label, text]) => (
                <div key={label}>
                  <dt>{label}</dt>
                  <dd>{text}</dd>
                </div>
              ))}
            </dl>
            <pre className="approval-input">{input.text}</pre>
            {input.truncated && (
              <p className="warning">
                표시 한도를 넘어 본문 일부를 생략했습니다. 전체 내용은 에이전트 세션 기록에서 확인하세요.
              </p>
            )}
            <p className="muted approval-scope">
              {item.session_scope ?? "이 요청은 한 번 승인 또는 거부만 지원합니다."}
            </p>
            <div className="actions">
              <button disabled={!ready} onClick={() => void resolve(item, "allow")}>
                한 번 승인
              </button>
              <button disabled={!ready} onClick={() => void resolve(item, "deny")}>
                거부
              </button>
              {item.session_scope && (
                <button disabled={!ready} onClick={() => void resolve(item, "allow_session")}>
                  항상 허용 · 현재 세션
                </button>
              )}
            </div>
            <details>
              <summary>요청 식별 정보</summary>
              <p className="muted">
                알림 #{item.id} · 세션 {item.session_id} · 요청 {item.request_id}
              </p>
            </details>
          </article>
        );
      })}
    </section>
  );
}
