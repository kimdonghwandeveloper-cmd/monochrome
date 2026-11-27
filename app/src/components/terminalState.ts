import type { Agent } from "../shared/Agent";
import type { AgentEventBody } from "../shared/AgentEventBody";
import type { TerminalEntry } from "../shared/TerminalEntry";
import type { ImageInput } from "../shared/ImageInput";

/** 저장 id로 중복을 제거하고 최신 세션의 최근 200개만 보관한다. */
export function mergeTerminal(a: TerminalEntry[], b: TerminalEntry[]): TerminalEntry[] {
  const entries = [...new Map([...a, ...b].map((entry) => [entry.id, entry])).values()].sort((x, y) => x.id - y.id);
  const session = entries.at(-1)?.event.session_id;
  return entries.filter((entry) => entry.event.session_id === session).slice(-200);
}

/** 원격 출력이 터미널 제어 코드나 링크를 실행하지 못하게 평문으로 바꾼다. */
export function terminalText(text: string): string {
  return text.replace(/\r\n?/g, "\n").replace(/[\x00-\x08\x0b-\x1f\x7f-\x9f]/g, "");
}

/** 구조화된 실행 이벤트를 읽을 수 있는 출력으로 표시한다. */
export function describeTerminal(body: AgentEventBody): string {
  switch (body.type) {
    case "message":
      return `${body.role === "user" ? "나" : "에이전트"}: ${body.text}`;
    case "attachments":
      return `첨부 이미지: ${body.images.map((image) => image.name).join(", ")}`;
    case "tool":
      return body.name === "token_usage" ? "" : `도구 · ${body.name}\n${body.detail}`;
    case "approval":
      return `승인 대기 · ${body.tool}\n${body.input_json}`;
    case "approval_resolved":
      return `승인 응답 · ${body.allow ? "허용" : "거부"}`;
    case "paused":
      return "일시정지 · 재개 대기";
    case "state":
      return `상태 · ${body.status}`;
    case "error":
      return `오류 · ${body.message}`;
    case "turn_completed":
      return body.failed ? "턴 실패" : "턴 종료";
    default:
      return "";
  }
}

/** 한 이벤트의 화면 표시만 제한하고 저장된 원문은 변경하지 않는다. */
export function terminalLine(entry: TerminalEntry): string {
  const raw = terminalText(describeTerminal(entry.event.body));
  if (!raw) return "";
  return `[${new Date(entry.event.at_ms).toLocaleTimeString()}] ${raw.slice(0, 16_384)}${raw.length > 16_384 ? "\n[긴 출력 일부 생략]" : ""}\n\n`;
}

/** 현재 이미지 입력을 실제로 전달할 수 있는 연결만 허용한다. */
export function supportsImages(agent: Agent): boolean {
  return agent.config.kind === "claude" || (agent.config.kind === "codex" && !agent.config.settings.codex_exec);
}

/** 파일 선택과 붙여넣기 모두 같은 개수·용량 제한을 적용한다. */
export function imageSelectionError(current: ImageInput[], files: File[]): string | null {
  if (current.length + files.length > 3) return "이미지는 최대 3개까지 첨부할 수 있습니다.";
  if (files.some((file) => !["image/png", "image/jpeg", "image/webp"].includes(file.type)))
    return "PNG·JPEG·WebP 이미지를 선택하세요.";
  if (files.some((file) => file.size > 2 * 1024 * 1024 || file.size === 0))
    return "이미지는 개당 2 MiB 이하여야 합니다.";
  if (
    current.reduce(
      (size, image) =>
        size +
        Math.floor((image.data_base64.length * 3) / 4) -
        (image.data_base64.endsWith("==") ? 2 : image.data_base64.endsWith("=") ? 1 : 0),
      0,
    ) +
      files.reduce((size, file) => size + file.size, 0) >
    4 * 1024 * 1024
  )
    return "첨부 이미지 합계는 4 MiB 이하여야 합니다.";
  return null;
}
