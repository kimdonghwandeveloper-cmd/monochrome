import test from "node:test";
import assert from "node:assert/strict";
import { applyCardEvent, emptyCardState, highestUsage } from "../src/components/agentCardState.ts";

/** 테스트용 실제 공통 형식의 세션 이벤트를 만든다. */
function event(body, session_id = "session-1") {
  return { agent_id: "agent-1", session_id, at_ms: 1000, body };
}

// 한 요청의 승인이 끝나도 나머지 승인을 기다려야 한다.
test("여러 승인 요청 중 하나를 해결해도 승인 대기 유지", () => {
  let state = emptyCardState();
  for (const body of [
    { type: "approval", request_id: "a", tool: "Write", input_json: "{}" },
    { type: "approval", request_id: "b", tool: "Bash", input_json: "{}" },
    { type: "approval_resolved", request_id: "a", allow: false },
  ]) state = applyCardEvent(state, event(body));
  assert.equal(state.status, "waiting");
  assert.deepEqual(Object.keys(state.approvals), ["b"]);
  state = applyCardEvent(state, event({ type: "turn_completed", failed: false, usage_json: "{}" }));
  assert.equal(state.status, "idle");
  assert.deepEqual(state.approvals, {});
});

test("새 세션은 이전 작업과 승인을 비우고 계정 한도는 유지", () => {
  const usage = [{ label: "weekly", used_percent: 75, resets_at_ms: null }];
  let state = emptyCardState(usage);
  state = applyCardEvent(state, event({ type: "message", role: "user", text: "이전 작업" }));
  state = applyCardEvent(state, event({ type: "approval", request_id: "a", tool: "Write", input_json: "{}" }));
  state = applyCardEvent(state, event({ type: "state", status: "running" }, "session-2"));
  assert.equal(state.task, "할당된 작업 없음");
  assert.deepEqual(state.approvals, {});
  assert.deepEqual(state.usage, usage);
});

test("사용자 지시는 유지하고 실제 도구 실행을 진행 단계에 표시", () => {
  let state = applyCardEvent(emptyCardState(), event({ type: "message", role: "user", text: "결제 구현" }));
  state = applyCardEvent(state, event({ type: "tool", name: "Edit", detail: "src/payment.rs" }));
  state = applyCardEvent(state, event({ type: "message", role: "assistant", text: "수정 중입니다" }));
  assert.equal(state.task, "결제 구현");
  assert.equal(state.stage, "Edit · src/payment.rs");
});

test("오류 출력만으로 실행 종료를 추측하지 않고 중지 이벤트를 반영", () => {
  let state = applyCardEvent(emptyCardState(), event({ type: "state", status: "running" }));
  state = applyCardEvent(state, event({ type: "error", message: "재시도 가능한 오류" }));
  assert.equal(state.status, "running");
  state = applyCardEvent(state, event({ type: "state", status: "stopped" }));
  assert.equal(state.status, "stopped");
  assert.equal(state.stage, "실행 중지");
});

test("창 순서와 무관하게 최대 사용률 선택, 만료 창은 0으로 반영", () => {
  const windows = [
    { label: "five_hour", used_percent: 99, resets_at_ms: 1000 },
    { label: "weekly", used_percent: 80, resets_at_ms: 5000 },
    { label: "review", used_percent: 10, resets_at_ms: null },
  ];
  assert.equal(highestUsage(windows, 999).label, "five_hour");
  assert.equal(highestUsage(windows, 1000).label, "weekly");
  assert.equal(highestUsage(windows, 5000).label, "review");
  assert.equal(windows[0].used_percent, 99);
});

test("누락·비정상 사용률을 실제 0%로 표시하지 않음", () => {
  assert.equal(highestUsage([], 1000), undefined);
  assert.equal(highestUsage([{ used_percent: NaN }, { used_percent: -1 }], 1000), undefined);
});

test("일시정지는 지시를 보존하고 승인을 비우며 재개·중지와 구분", () => {
  let state = applyCardEvent(emptyCardState(), event({ type: "message", role: "user", text: "진행하던 작업" }));
  state = applyCardEvent(state, event({ type: "approval", request_id: "a", tool: "Write", input_json: "{}" }));
  state = applyCardEvent(state, event({ type: "paused" }));
  assert.equal(state.status, "paused");
  assert.equal(state.task, "진행하던 작업");
  assert.deepEqual(state.approvals, {});
  state = applyCardEvent(state, event({ type: "usage", windows: [] }));
  assert.equal(state.status, "paused");
  const resumed = applyCardEvent(state, event({ type: "state", status: "starting" }));
  assert.equal(resumed.status, "starting");
  const stopped = applyCardEvent(state, event({ type: "state", status: "stopped" }));
  assert.equal(stopped.status, "stopped");
});
