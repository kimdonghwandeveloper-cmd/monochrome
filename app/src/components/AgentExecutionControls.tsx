import { useState } from "react";
import { daemon } from "../daemon";
import type { Agent } from "../shared/Agent";
import type { Request } from "../shared/Request";
import { isBusyStatus } from "./agentCardState";

/** 실제 실행 상태에 맞춰 지시·일시정지·재개·중지 요청을 보낸다. */
export default function AgentExecutionControls({
  agent,
  status,
  ready,
}: {
  agent: Agent;
  status: string;
  ready: boolean;
}) {
  const [editing, setEditing] = useState(false);
  const [prompt, setPrompt] = useState("");
  const [pending, setPending] = useState(false);
  const [error, setError] = useState("");
  const busy = isBusyStatus(status);
  const paused = status === "paused";
  const disabled = !ready || pending;
  /** 응답을 기다리는 동안 중복 클릭을 막고 거부 사유와 입력을 보존한다. */
  async function act(request: Request) {
    setPending(true);
    setError("");
    try {
      await daemon.request(request);
      if (request.method === "send_prompt") {
        setPrompt("");
        setEditing(false);
      }
    } catch (cause) {
      setError(String(cause));
    } finally {
      setPending(false);
    }
  }
  return (
    <div className="execution-controls" aria-label={`${agent.config.name} 실행 제어`} aria-busy={pending}>
      <div className="actions">
        <button
          type="button"
          disabled={disabled || busy}
          aria-expanded={editing}
          onClick={() => {
            setEditing(!editing);
            setError("");
          }}
        >
          지시
        </button>
        {paused ? (
          <button
            type="button"
            disabled={disabled}
            onClick={() => void act({ method: "resume_agent", agent_id: agent.id })}
          >
            재개
          </button>
        ) : (
          <button
            type="button"
            disabled={disabled || !busy}
            onClick={() => void act({ method: "pause_agent", agent_id: agent.id })}
          >
            일시정지
          </button>
        )}
        <button
          type="button"
          disabled={disabled || (!busy && !paused)}
          onClick={() => void act({ method: "stop_agent", agent_id: agent.id })}
        >
          중지
        </button>
      </div>
      {(paused || editing) && (
        <p className="muted execution-note">
          {agent.config.kind === "custom"
            ? "재개하면 마지막 지시로 명령을 처음부터 다시 실행합니다. 이미 수행한 작업을 확인하세요."
            : "일시정지는 현재 실행을 중단하고, 재개하면 대화 기록을 참고해 이어서 실행합니다. 수행한 파일 변경은 유지됩니다."}
        </p>
      )}
      {paused && (
        <p className="muted execution-note">
          중지를 누르면 재개 대기를 해제합니다. 새 지시를 보내면 이전 일시정지 작업을 대체합니다.
        </p>
      )}
      {editing && (
        <form
          onSubmit={(event) => {
            event.preventDefault();
            if (!disabled && !busy && prompt.trim()) void act({ method: "send_prompt", agent_id: agent.id, prompt });
          }}
        >
          <label>
            {agent.config.name}에게 보낼 지시
            <textarea
              autoFocus
              required
              disabled={disabled || busy}
              value={prompt}
              onChange={(event) => setPrompt(event.target.value)}
              placeholder="수행할 작업을 입력하세요."
            />
          </label>
          <div className="actions">
            <button type="submit" disabled={disabled || busy || !prompt.trim()}>
              지시 보내기
            </button>
            <button type="button" disabled={pending} onClick={() => setEditing(false)}>
              닫기
            </button>
          </div>
        </form>
      )}
      {pending && (
        <p className="muted" role="status">
          실행 제어 요청 처리 중…
        </p>
      )}
      {error && (
        <p className="error" role="alert">
          {error}
        </p>
      )}
    </div>
  );
}
