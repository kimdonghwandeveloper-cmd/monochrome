import type { PendingApproval } from "../shared/PendingApproval";

/** 서버가 부여한 알림 id로만 중복을 제거하고 먼저 온 요청부터 표시한다. */
export function orderApprovals(items: PendingApproval[]): PendingApproval[] {
  return [...new Map(items.map((item) => [item.id, item])).values()].sort((a, b) => a.id - b.id);
}

/** 요청을 코드로 해석하지 않고 사람이 읽을 JSON 텍스트로 표시한다. */
export function approvalInput(raw: string): { text: string; truncated: boolean } {
  let text = raw;
  try {
    text = JSON.stringify(JSON.parse(raw), null, 2);
  } catch {
    /* CLI의 비 JSON 입력도 원문으로 표시한다. */
  }
  const limit = 65_536;
  return { text: text.slice(0, limit), truncated: text.length > limit };
}

/** CLI가 보낸 도구 이름을 승인 종류로 표시한다. */
export function approvalLabel(tool: string): string {
  if (tool === "item/commandExecution/requestApproval") return "셸 명령 실행";
  if (tool === "item/fileChange/requestApproval") return "파일 변경";
  return tool || "도구 실행";
}

/** 큰 원문 JSON을 스크롤하기 전에 실행 명령·대상 경로·사유를 확인하게 한다. */
export function approvalSummary(raw: string): [string, string][] {
  try {
    const input = JSON.parse(raw);
    if (!input || typeof input !== "object" || Array.isArray(input)) return [];
    return [
      ["명령", input.command],
      ["대상 경로", input.file_path ?? input.path ?? input.grantRoot],
      ["요청 사유", input.reason],
    ].filter((entry): entry is [string, string] => typeof entry[1] === "string" && !!entry[1].trim());
  } catch {
    return [];
  }
}
