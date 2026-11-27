import { useEffect, useState } from "react";
import { useSearchParams } from "react-router-dom";
import Page from "../components/Page";
import AgentTerminal from "../components/AgentTerminal";
import type { MessageDraft } from "../components/MessageComposer";
import type { Agent } from "../shared/Agent";
import { daemon, useConnectionState } from "../daemon";

/** 에이전트 선택을 URL에 보존하고 전환해도 에이전트별 미전송 입력을 유지한다. */
export default function TerminalPage() {
  const connection = useConnectionState();
  const [params, setParams] = useSearchParams();
  const [agents, setAgents] = useState<Agent[]>([]);
  const [loaded, setLoaded] = useState(false);
  const [error, setError] = useState("");
  const [drafts, setDrafts] = useState<Record<string, MessageDraft>>({});
  useEffect(() => {
    if (connection.status !== "connected") return;
    let cancelled = false;
    let version = 0;
    /** 연결 변경과 재연결 시 최신 목록만 반영한다. */
    async function refresh() {
      const current = ++version;
      try {
        const body = await daemon.request({ method: "list_integrations" });
        if (cancelled || current !== version) return;
        if (body.kind !== "integrations") throw new Error("연결 목록을 확인할 수 없습니다.");
        setAgents(body.agents);
        setLoaded(true);
        setError("");
      } catch (cause) {
        if (!cancelled && current === version) setError(String(cause));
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
  const selected = params.get("agent");
  const agent = selected ? agents.find((agent) => agent.id === selected) : agents[0];
  return (
    <Page title="에이전트 터미널" description="실행 출력을 보면서 텍스트와 이미지를 전송합니다.">
      <label className="terminal-agent-select">
        에이전트 선택
        <select
          aria-label="터미널 에이전트 선택"
          value={agent?.id ?? ""}
          onChange={(event) => setParams({ agent: event.target.value })}
        >
          <option value="" disabled>
            에이전트를 선택하세요
          </option>
          {agents.map((agent) => (
            <option key={agent.id} value={agent.id}>
              {agent.config.name}
            </option>
          ))}
        </select>
      </label>
      {error && (
        <p className="error" role="alert">
          {error}
        </p>
      )}
      {!loaded && <p>연결 목록을 불러오는 중…</p>}
      {loaded && !agent && (
        <p className="muted">
          {agents.length ? "선택한 에이전트가 없습니다. 다른 연결을 선택하세요." : "에이전트를 먼저 추가해주세요."}
        </p>
      )}
      {agent && (
        <AgentTerminal
          key={`${agent.id}:${JSON.stringify(agent.config)}`}
          agent={agent}
          draft={drafts[agent.id] ?? { text: "", images: [] }}
          onDraft={(draft) => setDrafts((old) => ({ ...old, [agent.id]: draft }))}
        />
      )}
    </Page>
  );
}
