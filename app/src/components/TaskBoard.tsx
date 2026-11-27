import { useEffect, useState } from "react";
import type { DragEvent } from "react";
import { daemon, useConnectionState } from "../daemon";
import type { Agent } from "../shared/Agent";
import type { Request } from "../shared/Request";
import type { Task } from "../shared/Task";
import type { TaskInput } from "../shared/TaskInput";
import TaskForm from "./TaskForm";
import { isBusyStatus } from "./agentCardState";
import { blankTask, parseTaskDrag, taskEditable, taskRunnable, TASK_COLUMNS, TASK_MIME } from "./taskBoardState";

/** 작업을 등록·배정·실행하고 단계별 보드와 드래그·키보드 대안을 제공한다. */
export default function TaskBoard({
  agents,
  agentStatuses,
}: {
  agents: Agent[];
  agentStatuses: Record<string, string | null>;
}) {
  const connection = useConnectionState();
  const [tasks, setTasks] = useState<Task[]>([]);
  const [loading, setLoading] = useState(true);
  const [loaded, setLoaded] = useState(false);
  const [pending, setPending] = useState(false);
  const [error, setError] = useState("");
  const [revision, setRevision] = useState(0);
  const [editor, setEditor] = useState<{ task: Task | null } | null>(null);
  const ready = connection.status === "connected" && loaded && !pending;
  useEffect(() => {
    if (connection.status !== "connected") return;
    let cancelled = false;
    let finished = false;
    setLoading(true);
    const unsubscribe = daemon.subscribeEvents((event) => {
      if (
        event.kind === "tasks_changed" ||
        event.kind === "agents_changed" ||
        (event.kind === "agent_event" && ["state", "paused", "turn_completed"].includes(event.event.body.type))
      )
        setRevision((old) => old + 1);
    });
    void daemon
      .request({ method: "list_tasks" })
      .then((body) => {
        if (cancelled) return;
        if (body.kind !== "tasks") throw new Error("작업 보드 응답을 확인할 수 없습니다.");
        setTasks(body.tasks);
        setLoaded(true);
        setLoading(false);
        finished = true;
      })
      .catch((cause: unknown) => {
        if (!cancelled) {
          setError(String(cause));
          setLoading(false);
          finished = true;
        }
      });
    const timer = setInterval(() => {
      if (finished) setRevision((old) => old + 1);
    }, 15_000);
    return () => {
      cancelled = true;
      unsubscribe();
      clearInterval(timer);
    };
  }, [connection.status, revision]);
  /** 변경 요청이 실패해도 편집 입력을 유지하고 최신 목록을 다시 읽는다. */
  async function act(request: Request): Promise<boolean> {
    setPending(true);
    setError("");
    try {
      await daemon.request(request);
      return true;
    } catch (cause) {
      setError(String(cause));
      return false;
    } finally {
      setPending(false);
      setRevision((old) => old + 1);
    }
  }
  /** 단계·담당 변경을 화면에서 확인한 버전에만 적용한다. */
  async function change(task: Task, patch: Partial<TaskInput>, expectedRevision = task.revision) {
    if (!ready) return;
    await act({
      method: "update_task",
      task_id: task.id,
      expected_revision: expectedRevision,
      input: { ...task.input, ...patch },
    });
  }
  /** 앱의 작업 드래그만 받아 이동 대상으로 표시한다. */
  function dragOver(event: DragEvent) {
    if (ready && event.dataTransfer.types.includes(TASK_MIME)) {
      event.preventDefault();
      event.dataTransfer.dropEffect = "move";
    }
  }
  /** 카드에 저장된 버전을 서버에 보내 오래된 드래그를 거부한다. */
  function drop(event: DragEvent, patch: Partial<TaskInput>) {
    event.preventDefault();
    if (!ready) return;
    const data = parseTaskDrag(event.dataTransfer.getData(TASK_MIME));
    const task = tasks.find((item) => item.id === data?.id);
    if (task && data && taskEditable(task)) void change(task, patch, data.revision);
  }
  /** 사용자가 확인한 유휴 작업만 삭제한다. */
  function remove(task: Task) {
    if (window.confirm(`“${task.input.title}” 작업을 삭제할까요?`))
      void act({ method: "delete_task", task_id: task.id, expected_revision: task.revision });
  }
  return (
    <section className="task-board" aria-labelledby="task-board-title">
      <div className="task-board-heading">
        <div>
          <h2 id="task-board-title">작업 흐름</h2>
          <p className="muted">카드를 단계 또는 담당 대상으로 끌어 변경합니다. 선택 메뉴로도 변경할 수 있습니다.</p>
        </div>
        <div className="actions">
          <button
            disabled={!ready}
            onClick={() => {
              setEditor({ task: null });
              setError("");
            }}
          >
            + 새 작업
          </button>
          <button
            disabled={connection.status !== "connected" || loading || pending}
            onClick={() => {
              setError("");
              setRevision((old) => old + 1);
            }}
          >
            보드 새로고침
          </button>
        </div>
      </div>
      {connection.status !== "connected" && (
        <p className="warning" role="status">
          연결 끊김 · 작업 변경은 다시 연결된 뒤 가능합니다.
        </p>
      )}
      {error && (
        <p className="error" role="alert">
          {error}
        </p>
      )}
      {loading && (
        <p className="muted" role="status">
          작업을 불러오는 중…
        </p>
      )}
      {pending && (
        <p className="muted" role="status">
          작업 요청 처리 중…
        </p>
      )}
      {editor && (
        <TaskForm
          key={editor.task?.id ?? "new"}
          initial={editor.task?.input ?? blankTask()}
          agents={agents}
          editing={!!editor.task}
          disabled={!ready}
          onClose={() => setEditor(null)}
          onSave={async (input) => {
            const saved = await act(
              editor.task
                ? { method: "update_task", task_id: editor.task.id, expected_revision: editor.task.revision, input }
                : { method: "create_task", input },
            );
            if (saved) setEditor(null);
            return saved;
          }}
        />
      )}
      <div className="task-assignment" role="group" aria-label="드래그로 담당 변경">
        <span className="muted">담당 변경</span>
        {[{ id: "", name: "미배정" }, ...agents.map((agent) => ({ id: agent.id, name: agent.config.name }))].map(
          (agent) => (
            <div
              className="task-drop-target"
              data-agent-id={agent.id}
              key={agent.id}
              onDragOver={dragOver}
              onDrop={(event) => drop(event, { assigned_agent_id: agent.id || null })}
            >
              {agent.name}
            </div>
          ),
        )}
      </div>
      <div className="task-lanes">
        {TASK_COLUMNS.map(([status, label]) => {
          const items = tasks.filter((task) => task.input.status === status);
          return (
            <section
              className="task-lane"
              key={status}
              data-task-status={status}
              aria-label={`${label} 작업`}
              onDragOver={dragOver}
              onDrop={(event) => drop(event, { status })}
            >
              <h3>
                {label}
                <span className="tag">{items.length}</span>
              </h3>
              {items.map((task) => {
                const editable = ready && taskEditable(task);
                const agent = agents.find((item) => item.id === task.input.assigned_agent_id);
                const agentStatus = agent ? agentStatuses[agent.id] : null;
                // 담당의 상태를 모르거나, 실행 중이거나, 담당의 다른 작업이 실행·일시정지 중이면 실행을 막는다.
                const agentBusy =
                  !agentStatus ||
                  isBusyStatus(agentStatus) ||
                  tasks.some(
                    (item) =>
                      item.id !== task.id && item.input.assigned_agent_id === agent?.id && item.execution !== "idle",
                  );
                return (
                  <article
                    className="task-card"
                    key={task.id}
                    data-task-id={task.id}
                    aria-label={task.input.title}
                    draggable={editable}
                    onDragStart={(event) => {
                      event.dataTransfer.setData(TASK_MIME, JSON.stringify({ id: task.id, revision: task.revision }));
                      event.dataTransfer.effectAllowed = "move";
                    }}
                  >
                    <span className="muted task-id">#{task.id.slice(0, 6)}</span>
                    <h4>{task.input.title}</h4>
                    {task.input.description && (
                      <p className="task-description" title={task.input.description}>
                        {task.input.description}
                      </p>
                    )}
                    {task.execution !== "idle" && (
                      <p className="task-execution">
                        {task.execution === "paused" ? "일시정지 · 재개 대기" : "에이전트에서 실행 중"}
                        {agent && (
                          <>
                            {" "}
                            · <a href={`#agent-${agent.id}`}>실행 제어로 이동</a>
                          </>
                        )}
                      </p>
                    )}
                    <label className="task-select">
                      담당
                      <select
                        aria-label={`${task.input.title} 담당`}
                        disabled={!editable}
                        value={task.input.assigned_agent_id ?? ""}
                        onChange={(event) => void change(task, { assigned_agent_id: event.target.value || null })}
                      >
                        <option value="">미배정</option>
                        {agents.map((item) => (
                          <option key={item.id} value={item.id}>
                            {item.config.name}
                          </option>
                        ))}
                      </select>
                    </label>
                    <label className="task-select">
                      상태
                      <select
                        aria-label={`${task.input.title} 상태`}
                        disabled={!editable}
                        value={task.input.status}
                        onChange={(event) => void change(task, { status: event.target.value as TaskInput["status"] })}
                      >
                        {TASK_COLUMNS.map(([value, name]) => (
                          <option key={value} value={value}>
                            {name}
                          </option>
                        ))}
                      </select>
                    </label>
                    <div className="actions">
                      <button
                        disabled={!editable || !taskRunnable(task) || agentBusy}
                        onClick={() =>
                          void act({ method: "start_task", task_id: task.id, expected_revision: task.revision })
                        }
                      >
                        실행
                      </button>
                      <button
                        disabled={!editable}
                        onClick={() => {
                          setEditor({ task });
                          setError("");
                        }}
                      >
                        수정
                      </button>
                      <button disabled={!editable} onClick={() => remove(task)}>
                        삭제
                      </button>
                    </div>
                  </article>
                );
              })}
              {!items.length && <p className="muted task-empty">작업 없음</p>}
            </section>
          );
        })}
      </div>
      <p className="muted execution-note">
        단계를 옮기거나 담당을 바꾸는 것만으로 실행하지 않습니다. 정상 실행이 끝나면 검토로 이동하며, 완료는 직접
        지정합니다. 실행 중·일시정지 작업은 먼저 중지해야 변경할 수 있습니다.
      </p>
    </section>
  );
}
