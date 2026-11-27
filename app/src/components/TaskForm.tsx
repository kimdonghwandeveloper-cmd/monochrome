import { useState } from "react";
import type { Agent } from "../shared/Agent";
import type { TaskInput } from "../shared/TaskInput";
import { TASK_COLUMNS } from "./taskBoardState";

/** 작업을 저장하지 못하면 입력을 유지하는 생성·수정 폼을 제공한다. */
export default function TaskForm({
  initial,
  agents,
  editing,
  disabled,
  onSave,
  onClose,
}: {
  initial: TaskInput;
  agents: Agent[];
  editing: boolean;
  disabled: boolean;
  onSave: (input: TaskInput) => Promise<boolean>;
  onClose: () => void;
}) {
  const [input, setInput] = useState(initial);
  return (
    <form
      className="card task-form"
      aria-label={editing ? "작업 수정" : "새 작업"}
      onSubmit={(event) => {
        event.preventDefault();
        if (!disabled && input.title.trim()) void onSave(input);
      }}
    >
      <h3>{editing ? "작업 수정" : "새 작업"}</h3>
      <label>
        작업 제목
        <input
          autoFocus
          required
          maxLength={200}
          disabled={disabled}
          value={input.title}
          onChange={(event) => setInput({ ...input, title: event.target.value })}
        />
      </label>
      <label>
        작업 설명
        <textarea
          disabled={disabled}
          value={input.description}
          onChange={(event) => setInput({ ...input, description: event.target.value })}
          placeholder="실행할 내용과 검토 기준을 입력하세요."
        />
      </label>
      <label>
        담당 에이전트
        <select
          disabled={disabled}
          value={input.assigned_agent_id ?? ""}
          onChange={(event) => setInput({ ...input, assigned_agent_id: event.target.value || null })}
        >
          <option value="">미배정</option>
          {agents.map((agent) => (
            <option key={agent.id} value={agent.id}>
              {agent.config.name}
            </option>
          ))}
        </select>
      </label>
      {editing && (
        <label>
          작업 상태
          <select
            disabled={disabled}
            value={input.status}
            onChange={(event) => setInput({ ...input, status: event.target.value as TaskInput["status"] })}
          >
            {TASK_COLUMNS.map(([value, label]) => (
              <option key={value} value={value}>
                {label}
              </option>
            ))}
          </select>
        </label>
      )}
      <p className="muted execution-note">
        저장은 보드에만 반영됩니다. 담당을 정하고 작업 카드의 실행을 누르면 지시를 보냅니다.
      </p>
      <div className="actions">
        <button type="submit" disabled={disabled || !input.title.trim()}>
          작업 저장
        </button>
        <button type="button" disabled={disabled} onClick={onClose}>
          닫기
        </button>
      </div>
    </form>
  );
}
