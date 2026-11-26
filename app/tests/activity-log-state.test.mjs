import test from "node:test";
import assert from "node:assert/strict";
import { activityRow, liveActivity, matchesActivity, mergeActivities } from "../src/components/activityLogState.ts";

/** 같은 시각의 서로 다른 저장 이벤트를 만든다. */
function entry(id, body, agent_id = "claude") {
  return liveActivity(id, { agent_id, session_id: "session", at_ms: 1000, body });
}

test("Claude 파일 호출은 성공을 추측하지 않고 경로만 요약", () => {
  const row = activityRow(entry(1, { type: "tool", name: "Write", detail: JSON.stringify({ file_path: "D:/프로젝트/cat.txt", content: "고양이" }) }));
  assert.equal(row.category, "file");
  assert.equal(row.phase, "호출");
  assert.equal(row.title, "Write · D:/프로젝트/cat.txt");
  assert.equal(row.failed, false);
});

test("Codex 파일·셸 상태와 실패 종료 코드를 표시", () => {
  const file = entry(1, { type: "tool", name: "fileChange", detail: JSON.stringify({ status: "completed", changes: [{ path: "src/a.rs" }, { path: "src/b.rs" }] }) });
  assert.equal(activityRow(file).phase, "완료");
  assert.match(activityRow(file).title, /src\/a.rs, src\/b.rs/);
  const shell = entry(2, { type: "tool", name: "commandExecution", detail: JSON.stringify({ command: "cargo test", status: "completed", exitCode: 1, aggregatedOutput: "test failed" }) });
  assert.equal(activityRow(shell).phase, "실패");
  assert.equal(matchesActivity(shell, "shell", ""), true);
  assert.equal(matchesActivity(shell, "error", ""), true);
});

test("승인 대기·거부와 실행 실패를 구분", () => {
  const approval = entry(1, { type: "approval", request_id: "a", tool: "item/commandExecution/requestApproval", input_json: '{"command":"npm ci"}' });
  assert.equal(activityRow(approval).phase, "승인 대기");
  assert.equal(matchesActivity(approval, "shell", ""), true);
  assert.equal(matchesActivity(approval, "error", ""), false);
  const denied = entry(2, { type: "approval_resolved", request_id: "a", allow: false });
  assert.equal(activityRow(denied).title, "실행 거부");
  assert.equal(matchesActivity(denied, "error", ""), false);
});

test("같은 시각의 별개 이벤트는 유지하고 동일 저장 id만 중복 제거", () => {
  const a = entry(1, { type: "state", status: "running" });
  const b = entry(2, { type: "state", status: "running" });
  assert.deepEqual(mergeActivities([a, b], [a]).map(e => e.id), [2, 1]);
  const many = Array.from({ length: 240 }, (_, i) => entry(i + 1, { type: "state", status: "running" }));
  const recent = mergeActivities([], many);
  assert.equal(recent.length, 200);
  assert.equal(recent[0].id, 240);
  assert.equal(recent.at(-1).id, 41);
});

test("에이전트·오류 필터는 동시에 적용하며 상태 실패도 포함", () => {
  const a = entry(1, { type: "error", message: "한글 오류 <script>alert(1)</script>" }, "codex");
  assert.equal(matchesActivity(a, "error", "codex"), true);
  assert.equal(matchesActivity(a, "error", "claude"), false);
  assert.equal(matchesActivity(a, "file", ""), false);
  assert.equal(matchesActivity(entry(2, { type: "state", status: "failed" }), "error", ""), true);
  assert.equal(matchesActivity(entry(3, { type: "turn_completed", failed: true, usage_json: "{}" }), "error", ""), true);
});

test("한글 본문을 UTF-8 경계에서 제한하며 원본을 수정하지 않음", () => {
  const body = { type: "tool", name: "Bash", detail: "한글".repeat(5000) };
  const row = entry(1, body);
  assert.equal(row.truncated, true);
  assert.equal(new TextEncoder().encode(row.event.body.detail).length <= 8192, true);
  assert.equal(row.event.body.detail.includes("\ufffd"), false);
  assert.equal(body.detail.length, 10000);
  assert.equal(activityRow(row).title, "Bash");
});

test("본문·한도·세션 메타데이터는 활동 행에서 제외", () => {
  for (const body of [{ type: "message", role: "assistant", text: "응답" }, { type: "usage", windows: [] }, { type: "session", external_id: "external" }]) assert.equal(entry(1, body), undefined);
  assert.equal(entry(0, { type: "paused" }), undefined);
});
