import { useEffect, useState } from "react";
import { useNavigate } from "react-router-dom";
import Page from "../components/Page";
import AgentForm, { newConfig } from "../components/AgentForm";
import { daemon, useConnectionState } from "../daemon";
import type { AgentKind } from "../shared/AgentKind";
import type { Detection } from "../shared/Detection";

/** 종류 선택 후 설치·로그인을 확인하고 공식 CLI 연결을 등록한다 */
export default function AddAgentPage() {
  const connection = useConnectionState();
  const [kind, setKind] = useState<AgentKind>("claude");
  const [results, setResults] = useState<Detection[]>([]);
  const [error, setError] = useState("");
  const [checking, setChecking] = useState(false);
  const navigate = useNavigate();
  /** 모델을 실행하지 않고 설치 상태를 새로 확인한다 */
  async function detect() {
    setChecking(true);
    setError("");
    try {
      const body = await daemon.request({ method: "detect_agents" });
      if (body.kind === "detection") setResults(body.results);
    } catch (e) {
      setError(String(e));
    } finally {
      setChecking(false);
    }
  }
  useEffect(() => {
    if (connection.status === "connected") void detect();
  }, [connection.status]);
  const detected = results.find((d) => d.kind === kind);
  const ready = connection.status === "connected" && (kind === "custom" || detected?.logged_in);
  return (
    <Page title="에이전트 추가" description="에이전트 고르기 → 자동 확인 → 연결">
      <div className="actions">
        {(["claude", "codex", "custom", "ollama"] as const).map((k) => (
          <button key={k} aria-pressed={kind === k} onClick={() => setKind(k)}>
            {newConfig(k).name}
          </button>
        ))}
      </div>
      <div className="card">
        <h2>설치 확인</h2>
        {kind === "custom" ? (
          <p>실행 파일과 인자를 직접 지정합니다.</p>
        ) : (
          <>
            <p>{checking ? "설치와 로그인 확인 중…" : (detected?.detail ?? "데몬에 연결되면 자동 확인합니다.")}</p>
            {detected?.path && <p className="muted mono">{detected.path}</p>}
            {detected?.version && <p className="muted">{detected.version}</p>}
            <button disabled={checking || connection.status !== "connected"} onClick={() => void detect()}>
              다시 확인
            </button>
          </>
        )}
        {error && (
          <p className="error" role="alert">
            {error}
          </p>
        )}
      </div>
      {ready && (
        <div className="card">
          <AgentForm
            key={kind}
            initial={newConfig(kind)}
            models={detected?.models}
            onSave={async (config) => {
              await daemon.request({ method: "add_agent", config });
              navigate("/integrations");
            }}
          />
        </div>
      )}
      <p className="muted">Hermes와 Gemini 연동은 보류 중입니다.</p>
    </Page>
  );
}
