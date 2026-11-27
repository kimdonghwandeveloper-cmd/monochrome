import { useState } from "react";
import type { AgentConfig } from "../shared/AgentConfig";
import type { AgentKind } from "../shared/AgentKind";

/** 선택한 종류의 초기 연결 설정을 만든다 */
export function newConfig(kind: AgentKind): AgentConfig {
  return {
    kind,
    name: kind === "claude" ? "Claude Code" : kind === "codex" ? "Codex" : kind === "ollama" ? "Ollama" : "사용자 정의",
    command: [],
    settings: {
      role: "",
      permission: "manual",
      tools: ["Bash", "Read", "Edit", "Write", "Glob", "Grep"],
      cwd: "",
      sandbox: "read-only",
      model: "",
      codex_exec: false,
      claude_hook: false,
    },
  };
}

/** 등록·수정에서 동일한 고급 설정 폼을 사용한다 */
export default function AgentForm({
  initial,
  models = [],
  onSave,
}: {
  initial: AgentConfig;
  models?: string[];
  onSave: (config: AgentConfig) => Promise<void>;
}) {
  const [config, setConfig] = useState(initial);
  const [command, setCommand] = useState(JSON.stringify(initial.command));
  const [pending, setPending] = useState(false);
  const [error, setError] = useState("");
  /** 고급 설정 한 필드를 바꾼다 */
  function setting<K extends keyof AgentConfig["settings"]>(key: K, value: AgentConfig["settings"][K]) {
    setConfig((c) => ({ ...c, settings: { ...c.settings, [key]: value } }));
  }
  /** 명령 배열을 검증한 뒤 등록 또는 변경을 요청한다 */
  async function submit(event: React.FormEvent) {
    event.preventDefault();
    setPending(true);
    setError("");
    try {
      let args: unknown = config.command;
      if (config.kind === "custom") args = JSON.parse(command);
      if (!Array.isArray(args) || !args.every((v) => typeof v === "string"))
        throw new Error("명령은 문자열 JSON 배열이어야 합니다");
      await onSave({ ...config, command: args as string[] });
    } catch (e) {
      setError(String(e));
    } finally {
      setPending(false);
    }
  }
  return (
    <form className="agent-form" onSubmit={(e) => void submit(e)}>
      <label>
        이름
        <input
          required
          maxLength={100}
          value={config.name}
          onChange={(e) => setConfig({ ...config, name: e.target.value })}
        />
      </label>
      <label>
        작업 폴더 (절대 경로)
        <input
          required
          placeholder="D:\Projects\my-project"
          value={config.settings.cwd}
          onChange={(e) => setting("cwd", e.target.value)}
        />
      </label>
      {config.kind === "claude" && (
        <p className="muted">이 폴더의 .claude 설정과 훅이 실행될 수 있습니다. 전역 설정은 읽지 않습니다.</p>
      )}
      <label>
        역할
        <textarea value={config.settings.role} onChange={(e) => setting("role", e.target.value)} />
      </label>
      {config.kind !== "ollama" && config.kind !== "custom" && (
        <label>
          권한
          <select
            value={config.settings.permission}
            onChange={(e) => {
              const permission = e.target.value as "manual" | "read_only";
              setConfig((c) => ({
                ...c,
                settings: {
                  ...c.settings,
                  permission,
                  sandbox: permission === "read_only" ? "read-only" : c.settings.sandbox,
                },
              }));
            }}
          >
            <option value="manual">도구 실행 시 승인 요청</option>
            <option value="read_only">읽기 전용</option>
          </select>
        </label>
      )}
      {config.kind === "claude" && (
        <>
          <label>
            사용 도구 (쉼표로 구분)
            <input
              value={config.settings.tools.join(", ")}
              onChange={(e) =>
                setting(
                  "tools",
                  e.target.value
                    .split(",")
                    .map((s) => s.trim())
                    .filter(Boolean),
                )
              }
            />
          </label>
          <label className="check">
            <input
              type="checkbox"
              checked={config.settings.claude_hook}
              onChange={(e) => setting("claude_hook", e.target.checked)}
            />{" "}
            PermissionRequest HTTP 훅 대안 사용 (승인 대기 120초)
          </label>
        </>
      )}
      {config.kind === "codex" && (
        <>
          <label>
            샌드박스
            <select
              value={config.settings.sandbox}
              disabled={config.settings.permission === "read_only"}
              onChange={(e) => setting("sandbox", e.target.value as "read-only" | "workspace-write")}
            >
              <option value="read-only">read-only</option>
              <option value="workspace-write">workspace-write</option>
            </select>
          </label>
          <p className="muted">
            승인해도 샌드박스가 쓰기를 막으면 실패합니다. 사용자의 기존 Codex 훅은 함께 실행될 수 있습니다.
          </p>
          <label className="check">
            <input
              type="checkbox"
              checked={config.settings.codex_exec}
              onChange={(e) => setting("codex_exec", e.target.checked)}
            />{" "}
            exec 대안 사용 (승인·한도 조회 없음)
          </label>
        </>
      )}
      {config.kind !== "custom" && (
        <label>
          모델 {config.kind !== "ollama" && "(비우면 CLI 기본값)"}
          <input
            required={config.kind === "ollama"}
            list="ollama-models"
            value={config.settings.model}
            onChange={(e) => setting("model", e.target.value)}
          />
          <datalist id="ollama-models">
            {models.map((model) => (
              <option key={model} value={model} />
            ))}
          </datalist>
        </label>
      )}
      {config.kind === "custom" && (
        <>
          <label>
            실행 파일과 인자 (JSON 배열)
            <textarea
              className="mono"
              required
              value={command}
              placeholder={'["agent.exe", "--prompt", "{prompt}"]'}
              onChange={(e) => setCommand(e.target.value)}
            />
          </label>
          <p className="muted">
            각 인자의 {"{prompt}"}를 지시로 바꿉니다. 승인·사용량 조회가 없으며 권한은 실행 파일 자체 설정을 따릅니다.
          </p>
        </>
      )}
      {config.kind === "ollama" && (
        <p className="muted">
          로컬 대화 전용 · 도구 실행 없음 · 사용량 한도 없음. 모델을 받기 전 OLLAMA_MODELS를 D 드라이브로 지정하세요.
        </p>
      )}
      {error && (
        <p className="error" role="alert">
          {error}
        </p>
      )}
      <button disabled={pending} type="submit">
        {pending ? "저장하는 중…" : "연결 설정 저장"}
      </button>
    </form>
  );
}
