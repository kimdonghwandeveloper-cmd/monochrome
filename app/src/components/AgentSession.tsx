import { useEffect, useState } from "react";
import { daemon, useConnectionState } from "../daemon";
import type { Agent } from "../shared/Agent";
import type { AgentEvent } from "../shared/AgentEvent";
import type { AgentEventBody } from "../shared/AgentEventBody";
import type { UsageWindow } from "../shared/UsageWindow";

/** 기록 조회와 실시간 수신이 겹치면 동일 이벤트를 한 번만 표시한다 */
function mergeEvents(a: AgentEvent[], b: AgentEvent[]): AgentEvent[] {
  const events = Array.from(new Map([...a, ...b].map((e) => [JSON.stringify(e), e])).values()).sort((x, y) => x.at_ms - y.at_ms);
  const latest = events.at(-1)?.session_id;
  return events.filter((e) => e.session_id === latest);
}

/** 공통 이벤트를 사용자가 읽을 수 있는 텍스트로 바꾼다 */
function describe(body: AgentEventBody): string {
  switch (body.type) {
    case "message": return `${body.role === "user" ? "나" : "에이전트"}: ${body.text}`;
    case "tool": return `${body.name}\n${body.detail}`;
    case "error": return `오류: ${body.message}`;
    case "turn_completed": return `${body.failed ? "턴 실패" : "턴 종료"} · 토큰/결과: ${body.usage_json}`;
    case "state": return `상태: ${body.status}`;
    case "approval": return `승인 대기: ${body.tool}`;
    case "approval_resolved": return `승인 응답: ${body.allow ? "허용" : "거부"}`;
    default: return "";
  }
}

/** 연결 한 개의 마지막 세션을 이어 실행하고 승인과 한도를 확인한다 */
export default function AgentSession({ agent }: { agent: Agent }) {
  const connection = useConnectionState();
  const [events, setEvents] = useState<AgentEvent[]>([]);
  const [usage, setUsage] = useState<UsageWindow[]>([]);
  const [prompt, setPrompt] = useState("");
  const [error, setError] = useState("");
  const [pending, setPending] = useState(false);
  /** 저장된 기록을 재조회해 재연결·수신 지연을 복구한다 */
  async function load() {
    try {
      const body = await daemon.request({ method: "agent_history", agent_id: agent.id });
      if (body.kind === "history") { setEvents((old) => mergeEvents(body.events, old)); setUsage(body.usage); }
    } catch (e) { setError(String(e)); }
  }
  useEffect(() => {
    if (connection.status !== "connected") return;
    const unsubscribe = daemon.subscribeEvents((event) => {
      if (event.kind !== "agent_event" || event.event.agent_id !== agent.id) return;
      const incoming = event.event;
      setEvents((old) => mergeEvents(old, [incoming]));
      if (incoming.body.type === "usage") { const windows = incoming.body.windows; setUsage(windows); }
    });
    void load(); return unsubscribe;
  }, [agent.id, connection.status]);
  const approvals = new Map<string, Extract<AgentEventBody, { type: "approval" }>>();
  let status = "idle";
  for (const event of events) {
    const b = event.body;
    if (b.type === "approval") { approvals.set(b.request_id, b); status = "waiting"; }
    if (b.type === "approval_resolved") { approvals.delete(b.request_id); status = "running"; }
    if (b.type === "state") { status = b.status; if (status === "stopped" || status === "failed") approvals.clear(); }
    if (b.type === "turn_completed") { status = b.failed ? "failed" : "idle"; approvals.clear(); }
  }
  const busy = pending || ["starting", "running", "waiting"].includes(status);
  /** 지시 전송·중지·승인 요청의 오류를 화면에 표시한다 */
  async function act(work: () => Promise<unknown>) {
    setPending(true); setError("");
    try { await work(); } catch (e) { setError(String(e)); } finally { setPending(false); }
  }
  return <section className="agent-session" aria-label={`${agent.config.name} 세션`}>
    <div className="actions"><span className="tag">{status}</span><button disabled={pending} onClick={() => void load()}>기록 새로고침</button></div>
    <div className="usage-windows">{agent.config.kind === "ollama" ? "사용량 한도 없음" : agent.config.kind === "custom" || agent.config.settings.codex_exec ? "사용량 출처: 없음" : usage.length ? usage.map((w) => <div key={`${w.source}:${w.label}`}>
      <span>{w.label} ({w.window_minutes ?? "?"}분): {w.used_percent.toFixed(1)}%</span>
      <span className="muted"> · 초기화 {w.resets_at_ms ? new Date(w.resets_at_ms).toLocaleString() : "미확인"} · 마지막 수집값</span>
    </div>) : "사용량 확인 전"}</div>
    <div className="session-log" aria-label="세션 기록">{events.filter((e) => describe(e.body)).map((e, i) => <pre key={i} className={e.body.type === "error" ? "error" : ""}>{describe(e.body)}</pre>)}{!events.length && <p className="muted">아직 실행 기록이 없습니다.</p>}</div>
    {Array.from(approvals.values()).map((a) => <div className="approval" key={a.request_id}>
      <strong>승인 필요 · {a.tool}</strong><pre>{a.input_json}</pre>
      <div className="actions"><button disabled={pending} onClick={() => void act(() => daemon.request({ method: "resolve_approval", agent_id: agent.id, request_id: a.request_id, allow: true }))}>허용</button><button disabled={pending} onClick={() => void act(() => daemon.request({ method: "resolve_approval", agent_id: agent.id, request_id: a.request_id, allow: false }))}>거부</button></div>
    </div>)}
    <form onSubmit={(e) => { e.preventDefault(); void act(async () => { await daemon.request({ method: "send_prompt", agent_id: agent.id, prompt }); setPrompt(""); }); }}>
      <label>지시<textarea required value={prompt} onChange={(e) => setPrompt(e.target.value)} placeholder="이전 세션이 있으면 대화를 이어갑니다." /></label>
      <div className="actions"><button type="submit" disabled={busy || connection.status !== "connected" || !prompt.trim()}>지시 보내기</button><button type="button" disabled={!busy || pending} onClick={() => void act(() => daemon.request({ method: "stop_agent", agent_id: agent.id }))}>현재 턴 중지</button></div>
    </form>
    {error && <p className="error" role="alert">{error}</p>}
  </section>;
}
