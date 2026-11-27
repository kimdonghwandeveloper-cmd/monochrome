import test from "node:test";
import assert from "node:assert/strict";
import { blankTask, parseTaskDrag, taskEditable, taskRunnable } from "../src/components/taskBoardState.ts";

/** 보드 상태와 실제 실행 상태를 분리한 테스트 작업을 만든다. */
function task(status = "queued", execution = "idle", assigned_agent_id = "agent") {
  return { id: "task", revision: 7, execution, input: { ...blankTask(), status, assigned_agent_id } };
}

test("드래그는 식별자와 확인한 수정 버전만 전달", () => {
  assert.deepEqual(parseTaskDrag('{"id":"task","revision":7}'), { id: "task", revision: 7 });
  for (const raw of ["not json", "null", "[]", '{"id":"task"}', '{"id":"","revision":0}', '{"id":"task","revision":-1}', '{"id":"task","revision":1.5}', '{"id":"task","revision":4294967296}']) assert.equal(parseTaskDrag(raw), undefined);
});

test("보드 단계 이동은 실제 실행 상태를 만들지 않음", () => {
  assert.equal(taskEditable(task("in_progress")), true);
  assert.equal(taskRunnable(task("in_progress")), true);
  assert.deepEqual(blankTask(), { title: "", description: "", status: "queued", assigned_agent_id: null });
});

test("미배정·완료·실행 중·일시정지 작업은 실행 불가", () => {
  assert.equal(taskRunnable(task("queued", "idle", null)), false);
  assert.equal(taskRunnable(task("done")), false);
  for (const execution of ["running", "paused"]) {
    assert.equal(taskEditable(task("in_progress", execution)), false);
    assert.equal(taskRunnable(task("in_progress", execution)), false);
  }
  assert.equal(taskRunnable(task("review")), true);
});
