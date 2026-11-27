import { useEffect, useRef, useState } from "react";
import { daemon, useConnectionState } from "../daemon";
import type { Agent } from "../shared/Agent";
import type { TerminalEntry } from "../shared/TerminalEntry";
import TerminalOutput from "./TerminalOutput";
import MessageComposer from "./MessageComposer";
import type { MessageDraft } from "./MessageComposer";
import AgentExecutionControls from "./AgentExecutionControls";
import ApprovalQueue from "./ApprovalQueue";
import { mergeTerminal } from "./terminalState";
import { statusLabel } from "./agentCardState";

/** 한 에이전트의 실행 이력·상태·승인과 하단 메시지 입력을 연결한다. */
export default function AgentTerminal({
  agent,
  draft,
  onDraft,
}: {
  agent: Agent;
  draft: MessageDraft;
  onDraft: (draft: MessageDraft) => void;
}) {
  const connection = useConnectionState();
  const [entries, setEntries] = useState<TerminalEntry[]>([]);
  const [status, setStatus] = useState("idle");
  const [loaded, setLoaded] = useState(false);
  const [error, setError] = useState("");
  const [follow, setFollow] = useState(true);
  const refreshRef = useRef<(() => Promise<void>) | null>(null);
  useEffect(() => {
    setLoaded(false);
    if (connection.status !== "connected") return;
    let cancelled = false;
    let version = 0;
    let debounce: ReturnType<typeof setTimeout> | undefined;
    /** 실시간 수신과 조회가 겹쳐도 저장 id로 합치고 최신 응답만 반영한다. */
    async function refresh() {
      const current = ++version;
      try {
        const body = await daemon.request({ method: "terminal_history", agent_id: agent.id });
        if (cancelled || current !== version) return;
        if (body.kind !== "terminal") throw new Error("실행 출력 응답을 확인할 수 없습니다.");
        setEntries((old) => mergeTerminal(body.entries, old));
        setStatus(body.status);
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
      if (event.kind !== "agent_event" || event.event.agent_id !== agent.id) return;
      setEntries((old) => mergeTerminal(old, [{ id: event.record_id, event: event.event }]));
      if (event.event.body.type === "state") setStatus(event.event.body.status);
      if (event.event.body.type === "paused") setStatus("paused");
      if (event.event.body.type === "approval") setStatus("waiting");
      clearTimeout(debounce);
      debounce = setTimeout(() => void refresh(), 200);
    });
    const timer = setInterval(() => void refresh(), 15_000);
    void refresh();
    return () => {
      cancelled = true;
      clearTimeout(debounce);
      clearInterval(timer);
      unsubscribe();
      refreshRef.current = null;
    };
  }, [agent.id, connection.status]);
  const ready = loaded && connection.status === "connected";
  return (
    <section className="agent-terminal" aria-label={`${agent.config.name} 터미널`}>
      <div className="terminal-toolbar">
        <strong>
          {agent.config.name} <span className={`tag status-${status}`}>{statusLabel(status)}</span>
        </strong>
        <label>
          <input type="checkbox" checked={follow} onChange={(event) => setFollow(event.target.checked)} />새 출력
          따라가기
        </label>
        <button disabled={connection.status !== "connected"} onClick={() => void refreshRef.current?.()}>
          출력 새로고침
        </button>
      </div>
      <p className="muted">
        {agent.config.settings.cwd} · 마지막 세션의 최근 200개 이벤트 · 아래 입력은 에이전트의 새 지시로 전달됩니다.
      </p>
      {connection.status !== "connected" && (
        <p className="warning" role="status">
          연결 끊김 · 작성 중인 입력은 유지됩니다.
        </p>
      )}
      {!loaded && !error && <p role="status">실행 출력을 불러오는 중…</p>}
      {error && (
        <p className="error" role="alert">
          {error}
        </p>
      )}
      <TerminalOutput entries={entries} follow={follow} />
      <MessageComposer
        agent={agent}
        draft={draft}
        onChange={onDraft}
        ready={ready}
        busy={["starting", "running", "waiting"].includes(status)}
        onSend={async (draft) => {
          await daemon.request({
            method: "send_message",
            agent_id: agent.id,
            prompt: draft.text,
            images: draft.images,
          });
          return true;
        }}
      />
      <AgentExecutionControls agent={agent} status={status} ready={ready} />
      <ApprovalQueue agents={[agent]} agentId={agent.id} />
    </section>
  );
}
