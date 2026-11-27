import type { AgentEvent } from "../shared/AgentEvent";
import type { UsageWindow } from "../shared/UsageWindow";

export type CardState = {
  sessionId: string | null;
  status: string;
  task: string;
  stage: string;
  approvals: Record<string, string>;
  usage: UsageWindow[];
};

/** 아직 실행하지 않은 카드의 상태를 만든다. */
export function emptyCardState(usage: UsageWindow[] = []): CardState {
  return { sessionId: null, status: "idle", task: "할당된 작업 없음", stage: "다음 지시 대기", approvals: {}, usage };
}

/** 세션 전환과 여러 승인 요청을 반영해 실제 이벤트로 카드 상태를 갱신한다. */
export function applyCardEvent(previous: CardState, event: AgentEvent): CardState {
  const state =
    event.session_id === previous.sessionId
      ? { ...previous, approvals: { ...previous.approvals } }
      : { ...emptyCardState(previous.usage), sessionId: event.session_id };
  const body = event.body;
  switch (body.type) {
    case "paused":
      state.status = "paused";
      state.stage = "일시정지 중 · 재개 대기";
      state.approvals = {};
      break;
    case "state":
      state.status = body.status;
      if (["stopped", "failed", "idle"].includes(body.status)) {
        state.approvals = {};
        state.stage =
          body.status === "failed" ? "실행 실패" : body.status === "stopped" ? "실행 중지" : "다음 지시 대기";
      } else if (body.status === "running" || body.status === "starting") state.stage = "지시 처리 중";
      break;
    case "message":
      if (body.role === "user") {
        state.task = body.text;
        state.stage = "지시 처리 중";
      }
      break;
    case "tool":
      state.stage = `${body.name}${body.detail ? ` · ${body.detail}` : ""}`;
      break;
    case "approval":
      state.approvals[body.request_id] = body.tool;
      state.status = "waiting";
      state.stage = `승인 필요 · ${body.tool}`;
      break;
    case "approval_resolved":
      delete state.approvals[body.request_id];
      state.status = Object.keys(state.approvals).length ? "waiting" : "running";
      state.stage = state.status === "waiting" ? "남은 승인 대기" : "승인 응답 전달 · 실행 중";
      break;
    case "turn_completed":
      state.status = body.failed ? "failed" : "idle";
      state.stage = body.failed ? "턴 실패" : "턴 완료 · 다음 지시 대기";
      state.approvals = {};
      break;
    case "error":
      state.stage = `오류 · ${body.message}`;
      break;
    case "usage":
      state.usage = body.windows;
      break;
  }
  return state;
}

/** 유효한 한도 창 중 사용률이 가장 높은 창을 고르고 지난 초기화 시각을 반영한다. */
export function highestUsage(windows: UsageWindow[], now: number): UsageWindow | undefined {
  return windows
    .filter((window) => Number.isFinite(window.used_percent) && window.used_percent >= 0)
    .map((window) => ({
      ...window,
      used_percent: window.resets_at_ms !== null && window.resets_at_ms <= now ? 0 : window.used_percent,
    }))
    .reduce<UsageWindow | undefined>(
      (highest, window) => (!highest || window.used_percent > highest.used_percent ? window : highest),
      undefined,
    );
}

/** 턴을 처리하는 중(시작·실행·승인 대기)이라 새 지시를 받을 수 없는 상태인지 확인한다. */
export function isBusyStatus(status: string | null | undefined): boolean {
  return status === "starting" || status === "running" || status === "waiting";
}

/** CLI 내부 상태를 카드에 표시할 한국어로 바꾼다. */
export function statusLabel(status: string): string {
  const labels: Record<string, string> = {
    idle: "유휴",
    starting: "시작 중",
    running: "실행 중",
    waiting: "승인 대기",
    paused: "일시정지",
    stopped: "중지됨",
    failed: "오류",
  };
  return labels[status] ?? "상태 확인 필요";
}
