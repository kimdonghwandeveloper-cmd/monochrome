import test from "node:test";
import assert from "node:assert/strict";
import { orderApprovals, approvalInput, approvalLabel, approvalSummary } from "../src/components/approvalQueueState.ts";

test("요청 id가 같아도 알림 id가 다르면 보존하고 알림 순서로 정렬", () => {
  const a = { id: 2, request_id: "0", agent_id: "a" };
  const b = { id: 1, request_id: "0", agent_id: "b" };
  assert.deepEqual(orderApprovals([a, b, a]), [b, a]);
});

test("입력은 JSON 텍스트로 표시하고 과도한 본문은 표시만 제한", () => {
  const raw = JSON.stringify({ content: "<script>window.executed=true</script>", path: "라면.txt" });
  assert.deepEqual(JSON.parse(approvalInput(raw).text), JSON.parse(raw));
  assert.equal(approvalInput("not json").text, "not json");
  const large = "한".repeat(70_000);
  assert.equal(approvalInput(large).truncated, true);
  assert.equal(approvalInput(large).text.length, 65_536);
  assert.equal(large.length, 70_000);
});

test("CLI 요청 종류를 읽을 수 있게 표시", () => {
  assert.equal(approvalLabel("item/commandExecution/requestApproval"), "셸 명령 실행");
  assert.equal(approvalLabel("item/fileChange/requestApproval"), "파일 변경");
  assert.equal(approvalLabel("Write"), "Write");
});

test("명령·대상·사유는 문자열만 요약하고 비정상 입력은 실행하지 않음", () => {
  assert.deepEqual(approvalSummary(JSON.stringify({ command: "echo 라면", reason: "승인 필요", file_path: "라면.txt" })), [["명령", "echo 라면"], ["대상 경로", "라면.txt"], ["요청 사유", "승인 필요"]]);
  for (const raw of ["null", "[]", "bad", '{"command":{},"reason":false}']) assert.deepEqual(approvalSummary(raw), []);
});
