import type { ActivityEntry } from "../shared/ActivityEntry";
import type { AgentEvent } from "../shared/AgentEvent";

export type ActivityFilter = "all" | "file" | "shell" | "error";
export type ActivityRow = {
  category: "file" | "shell" | "error" | "other";
  phase: string;
  title: string;
  detail: string;
  failed: boolean;
};
export const ACTIVITY_LIMIT = 200;

/** UTF-8 문자 경계를 유지하며 실시간 본문을 서버의 로그 표시 제한과 맞춘다. */
function limitText(text: string, limit: number): string {
  const bytes = new TextEncoder().encode(text);
  if (bytes.length <= limit) return text;
  let end = limit;
  while ((bytes[end] & 0xc0) === 0x80) end--;
  return new TextDecoder().decode(bytes.subarray(0, end));
}

/** 활동 대상 이벤트만 받아 원본 이벤트를 수정하지 않고 표시 크기를 제한한다. */
export function liveActivity(id: number, event: AgentEvent): ActivityEntry | undefined {
  if (!Number.isSafeInteger(id) || id <= 0) return undefined;
  const body = { ...event.body };
  let truncated = false;
  /** 본문 필드의 길이를 제한하고 잘림 여부를 남긴다. */
  function clip(text: string, limit = 8192): string {
    const clipped = limitText(text, limit);
    if (clipped !== text) truncated = true;
    return clipped;
  }
  switch (body.type) {
    case "tool":
      body.name = clip(body.name, 256);
      body.detail = clip(body.detail);
      break;
    case "approval":
      body.tool = clip(body.tool, 256);
      body.input_json = clip(body.input_json);
      break;
    case "error":
      body.message = clip(body.message);
      break;
    case "turn_completed":
      body.usage_json = clip(body.usage_json);
      break;
    case "state":
    case "paused":
    case "approval_resolved":
      break;
    default:
      return undefined;
  }
  return { id, event: { ...event, body }, truncated };
}

/** 조회와 실시간 수신의 중복을 저장 id로 제거하고 최근 200건만 유지한다. */
export function mergeActivities(current: ActivityEntry[], incoming: ActivityEntry[]): ActivityEntry[] {
  return Array.from(new Map([...current, ...incoming].map((entry) => [entry.id, entry])).values())
    .sort((a, b) => b.id - a.id)
    .slice(0, ACTIVITY_LIMIT);
}

/** 도구 이름으로 파일·셸·기타 활동을 구분한다. */
function toolCategory(name: string): ActivityRow["category"] {
  if (
    ["Write", "Edit", "MultiEdit", "NotebookEdit", "fileChange", "file_change", "apply_patch"].includes(name) ||
    name === "item/fileChange/requestApproval"
  )
    return "file";
  if (
    ["Bash", "shell", "commandExecution", "command_execution", "exec_command"].includes(name) ||
    name === "item/commandExecution/requestApproval"
  )
    return "shell";
  return "other";
}

/** 도구 JSON에서 알려진 경로·명령·상태만 요약하고 본문은 별도로 보존한다. */
function toolRow(name: string, detail: string, approval: boolean): ActivityRow {
  let data: Record<string, unknown> = {};
  try {
    const value: unknown = JSON.parse(detail);
    if (value && typeof value === "object" && !Array.isArray(value)) data = value as Record<string, unknown>;
  } catch {
    /* 일반 텍스트·잘린 JSON은 원문 상세에서 확인한다. */
  }
  const paths = Array.isArray(data.changes)
    ? data.changes
        .flatMap((change: unknown) => {
          if (change && typeof change === "object" && "path" in change && typeof change.path === "string")
            return [change.path];
          return [];
        })
        .join(", ")
    : "";
  const subject = [data.file_path, data.path, data.notebook_path, data.command, paths].find(
    (value) => typeof value === "string" && value.length > 0,
  );
  const failed =
    data.status === "failed" ||
    (typeof data.exitCode === "number" && data.exitCode !== 0) ||
    (typeof data.exit_code === "number" && data.exit_code !== 0);
  const completed = data.status === "completed" || data.status === "done";
  const phase = approval
    ? "승인 대기"
    : failed
      ? "실패"
      : completed
        ? "완료"
        : data.status === "inProgress" || data.status === "in_progress"
          ? "실행 중"
          : "호출";
  return {
    category: toolCategory(name),
    phase,
    title: subject ? `${name} · ${String(subject).slice(0, 240)}` : name,
    detail,
    failed: !approval && failed,
  };
}

/** 이벤트를 한국어 활동 행으로 바꾸고 호출·승인·완료·실패를 구분한다. */
export function activityRow(entry: ActivityEntry): ActivityRow {
  const body = entry.event.body;
  switch (body.type) {
    case "tool":
      return toolRow(body.name, body.detail, false);
    case "approval":
      return toolRow(body.tool, body.input_json, true);
    case "error":
      return {
        category: "error",
        phase: "오류",
        title: body.message.slice(0, 240),
        detail: body.message,
        failed: true,
      };
    case "turn_completed":
      return {
        category: body.failed ? "error" : "other",
        phase: body.failed ? "실패" : "완료",
        title: body.failed ? "턴 실패" : "턴 완료",
        detail: body.usage_json,
        failed: body.failed,
      };
    case "state":
      return {
        category: body.status === "failed" ? "error" : "other",
        phase: "상태",
        title:
          (
            {
              idle: "유휴",
              starting: "시작 중",
              running: "실행 중",
              waiting: "승인 대기",
              stopped: "중지됨",
              failed: "실행 실패",
            } as Record<string, string>
          )[body.status] ?? body.status,
        detail: body.status,
        failed: body.status === "failed",
      };
    case "paused":
      return {
        category: "other",
        phase: "상태",
        title: "일시정지 · 재개 대기",
        detail: "현재 실행을 중단하고 세션 기록을 보존했습니다.",
        failed: false,
      };
    case "approval_resolved":
      return {
        category: "other",
        phase: "승인 응답",
        title: body.allow ? "실행 허용" : "실행 거부",
        detail: `요청 ${body.request_id}`,
        failed: false,
      };
    default:
      return { category: "other", phase: "기타", title: "기타 이벤트", detail: "", failed: false };
  }
}

/** 이미 만든 활동 행으로 필터를 판정한다. 오류 필터에는 명시적 오류와 실패한 셸·파일 작업을 함께 포함한다. */
export function matchesRow(entry: ActivityEntry, row: ActivityRow, filter: ActivityFilter, agentId: string): boolean {
  if (agentId && entry.event.agent_id !== agentId) return false;
  return filter === "all" || (filter === "error" ? row.failed : row.category === filter);
}

/** 항목 하나가 선택한 종류·에이전트 필터에 맞는지 확인한다. */
export function matchesActivity(entry: ActivityEntry, filter: ActivityFilter, agentId: string): boolean {
  return matchesRow(entry, activityRow(entry), filter, agentId);
}
