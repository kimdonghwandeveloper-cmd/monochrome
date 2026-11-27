import type { Task } from "../shared/Task";
import type { TaskInput } from "../shared/TaskInput";

export const TASK_MIME = "application/x-monochrome-task";
export const TASK_COLUMNS = [
  ["queued", "대기"],
  ["in_progress", "진행 중"],
  ["review", "검토"],
  ["done", "완료"],
] as const;

/** 새 작업은 미배정·대기 상태로 준비한다. */
export function blankTask(): TaskInput {
  return { title: "", description: "", status: "queued", assigned_agent_id: null };
}

/** 다른 형식의 드래그 데이터나 잘못된 수정 버전을 거부한다. */
export function parseTaskDrag(raw: string): { id: string; revision: number } | undefined {
  try {
    const value: unknown = JSON.parse(raw);
    if (!value || typeof value !== "object" || !("id" in value) || !("revision" in value)) return undefined;
    if (
      typeof value.id !== "string" ||
      !value.id ||
      value.id.length > 128 ||
      typeof value.revision !== "number" ||
      !Number.isSafeInteger(value.revision) ||
      value.revision < 0 ||
      value.revision > 0xffffffff
    )
      return undefined;
    return { id: value.id, revision: value.revision };
  } catch {
    return undefined;
  }
}

/** 실행·일시정지 중인 작업은 배정·수정·삭제·재실행하지 않는다. */
export function taskEditable(task: Task): boolean {
  return task.execution === "idle";
}

/** 담당이 있고 완료 단계가 아닌 유휴 작업만 실행 대상으로 삼는다. */
export function taskRunnable(task: Task): boolean {
  return taskEditable(task) && task.input.assigned_agent_id !== null && task.input.status !== "done";
}
