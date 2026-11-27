import { useEffect, useState } from "react";
import { Link } from "react-router-dom";
import Page from "../components/Page";
import AgentForm from "../components/AgentForm";
import AgentSession from "../components/AgentSession";
import { daemon, useConnectionState } from "../daemon";
import type { Agent } from "../shared/Agent";

/** 연결 목록과 고급 설정, 연동 확인용 지시·승인 화면을 보여준다 */
export default function IntegrationsPage() {
  const connection = useConnectionState();
  const [agents, setAgents] = useState<Agent[]>([]);
  const [error, setError] = useState("");
  const [loaded, setLoaded] = useState(false);
  const [editing, setEditing] = useState<string | null>(null);
  /** 데몬에 등록된 연결만 조회한다 */
  async function refresh() {
    try {
      const body = await daemon.request({ method: "list_integrations" });
      if (body.kind === "integrations") {
        setAgents(body.agents);
        setLoaded(true);
        setError("");
      }
    } catch (e) {
      setError(String(e));
    }
  }
  useEffect(() => {
    if (connection.status !== "connected") return;
    void refresh();
    return daemon.subscribeEvents((event) => {
      if (event.kind === "agents_changed") void refresh();
    });
  }, [connection.status]);
  /** 작은 이미지 파일만 읽어 인증된 연결로 업로드한다 */
  async function upload(agentId: string, file: File | undefined) {
    if (!file) return;
    try {
      if (file.size > 2 * 1024 * 1024) throw new Error("아이콘은 2 MiB 이하여야 합니다");
      const data = await new Promise<string>((resolve, reject) => {
        const reader = new FileReader();
        reader.onload = () => resolve(String(reader.result).split(",")[1]);
        reader.onerror = () => reject(new Error("이미지를 읽지 못했습니다"));
        reader.readAsDataURL(file);
      });
      await daemon.request({ method: "set_agent_icon", agent_id: agentId, data_base64: data });
    } catch (e) {
      setError(String(e));
    }
  }
  /** 삭제 대상을 사용자에게 보여준 뒤 연결과 소속 기록을 삭제한다 */
  async function remove(agent: Agent) {
    if (!window.confirm(`${agent.config.name} 연결과 세션 기록을 삭제할까요?`)) return;
    try {
      await daemon.request({ method: "delete_agent", agent_id: agent.id });
    } catch (e) {
      setError(String(e));
    }
  }
  return (
    <Page title="연동" description="연결 설정을 관리하고 지시·승인·사용량 수집을 확인합니다.">
      <p>
        <Link to="/agents/new">+ 에이전트 추가</Link>
      </p>
      {error && (
        <p className="error" role="alert">
          {error}
        </p>
      )}
      {!loaded && (
        <p className="muted">{connection.status === "connected" ? "불러오는 중…" : "데몬 연결을 기다립니다."}</p>
      )}
      {loaded && !agents.length && <p className="muted">연결된 에이전트가 없습니다.</p>}
      {agents.map((agent) => (
        <article className="card integration" key={agent.id}>
          <div className="agent-heading">
            {agent.icon ? (
              <img className="agent-icon" src={agent.icon} alt="" />
            ) : (
              <span className="agent-icon initials">{agent.config.name.slice(0, 2).toUpperCase()}</span>
            )}
            <div>
              <h2>{agent.config.name}</h2>
              <p className="muted">
                {agent.config.kind} · {agent.config.settings.cwd}
              </p>
            </div>
          </div>
          {agent.config.kind === "claude" && agent.project_settings && (
            <p className="warning">작업 폴더에 .claude 설정이 있습니다. 저장소의 설정·훅이 실행될 수 있습니다.</p>
          )}
          <div className="actions">
            <button onClick={() => setEditing(editing === agent.id ? null : agent.id)}>
              고급 설정 {editing === agent.id ? "닫기" : "변경"}
            </button>
            <label className="upload-button">
              아이콘 업로드
              <input
                type="file"
                accept="image/png,image/jpeg,image/webp"
                onChange={(e) => {
                  void upload(agent.id, e.target.files?.[0]);
                  e.target.value = "";
                }}
              />
            </label>
            {agent.icon && (
              <button
                onClick={() =>
                  void daemon
                    .request({ method: "set_agent_icon", agent_id: agent.id, data_base64: null })
                    .catch((e) => setError(String(e)))
                }
              >
                아이콘 초기화
              </button>
            )}
            <button className="danger" onClick={() => void remove(agent)}>
              연결 삭제
            </button>
          </div>
          {editing === agent.id && (
            <AgentForm
              key={JSON.stringify(agent.config)}
              initial={agent.config}
              onSave={async (config) => {
                await daemon.request({ method: "update_agent", agent_id: agent.id, config });
                setEditing(null);
              }}
            />
          )}
          <AgentSession agent={agent} />
        </article>
      ))}
    </Page>
  );
}
