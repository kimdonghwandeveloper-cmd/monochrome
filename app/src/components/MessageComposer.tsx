import { useEffect, useRef, useState } from "react";
import type { ClipboardEvent } from "react";
import type { Agent } from "../shared/Agent";
import type { ImageInput } from "../shared/ImageInput";
import { imageSelectionError, supportsImages } from "./terminalState";

export type MessageDraft = { text: string; images: ImageInput[] };

/** 텍스트·클립보드 이미지·파일 첨부를 보존하고 명시적인 전송만 수행한다. */
export default function MessageComposer({
  agent,
  draft,
  onChange,
  ready,
  busy,
  onSend,
}: {
  agent: Agent;
  draft: MessageDraft;
  onChange: (draft: MessageDraft) => void;
  ready: boolean;
  busy: boolean;
  onSend: (draft: MessageDraft) => Promise<boolean>;
}) {
  const [pending, setPending] = useState(false);
  const [reading, setReading] = useState(false);
  const [error, setError] = useState("");
  const latest = useRef(draft);
  latest.current = draft;
  const live = useRef(true);
  const processing = useRef(false);
  const sending = useRef(false);
  useEffect(() => {
    live.current = true;
    return () => {
      live.current = false;
    };
  }, []);
  const imagesAllowed = supportsImages(agent);
  /** 선택 파일을 data URL로 읽고 이름과 실제 MIME을 함께 준비한다. */
  async function addImages(files: File[]) {
    if (!files.length || processing.current || sending.current) return;
    if (!imagesAllowed) {
      setError("이 연결은 텍스트 입력만 지원합니다.");
      return;
    }
    const invalid = imageSelectionError(latest.current.images, files);
    if (invalid) {
      setError(invalid);
      return;
    }
    processing.current = true;
    setReading(true);
    setError("");
    try {
      const images = await Promise.all(
        files.map(
          (file) =>
            new Promise<ImageInput>((resolve, reject) => {
              const reader = new FileReader();
              reader.onload = () =>
                resolve({ name: file.name, mime: file.type, data_base64: String(reader.result).split(",")[1] });
              reader.onerror = () => reject(new Error("이미지를 읽을 수 없습니다."));
              reader.readAsDataURL(file);
            }),
        ),
      );
      if (live.current) onChange({ ...latest.current, images: [...latest.current.images, ...images] });
    } catch (cause) {
      if (live.current) setError(String(cause));
    } finally {
      processing.current = false;
      if (live.current) setReading(false);
    }
  }
  /** 이미지와 텍스트가 함께 있는 클립보드도 현재 커서 위치의 텍스트를 유지한다. */
  function paste(event: ClipboardEvent<HTMLTextAreaElement>) {
    const files = Array.from(event.clipboardData.files);
    if (!files.length) return;
    event.preventDefault();
    const text = event.clipboardData.getData("text/plain");
    if (text) {
      const start = event.currentTarget.selectionStart;
      const end = event.currentTarget.selectionEnd;
      const updated = {
        ...latest.current,
        text: latest.current.text.slice(0, start) + text + latest.current.text.slice(end),
      };
      latest.current = updated;
      onChange(updated);
    }
    void addImages(files);
  }
  /** 전송 실패 시 내용과 첨부를 유지하고 중복 전송을 차단한다. */
  async function send() {
    if (!ready || busy || processing.current || sending.current || !draft.text.trim()) return;
    if (new TextEncoder().encode(draft.text).length > 128 * 1024) {
      setError("입력은 UTF-8 기준 128 KiB 이하여야 합니다.");
      return;
    }
    sending.current = true;
    setPending(true);
    setError("");
    try {
      if ((await onSend(draft)) && live.current) onChange({ text: "", images: [] });
    } catch (cause) {
      if (live.current) setError(String(cause));
    } finally {
      sending.current = false;
      if (live.current) setPending(false);
    }
  }
  return (
    <form
      className="message-composer"
      aria-label={`${agent.config.name} 메시지 작성`}
      onSubmit={(event) => {
        event.preventDefault();
        void send();
      }}
    >
      <label>
        에이전트에게 보낼 내용
        <textarea
          aria-label="메시지 입력"
          placeholder="내용을 입력하거나 붙여넣으세요. Enter는 줄바꿈, Ctrl+Enter는 전송입니다."
          value={draft.text}
          disabled={pending}
          onChange={(event) => onChange({ ...draft, text: event.target.value })}
          onPaste={paste}
          onKeyDown={(event) => {
            if (event.ctrlKey && event.key === "Enter" && !event.nativeEvent.isComposing) {
              event.preventDefault();
              void send();
            }
          }}
        />
      </label>
      {draft.images.length > 0 && (
        <div className="message-images">
          {draft.images.map((image, index) => (
            <figure key={`${index}-${image.name}`}>
              <img src={`data:${image.mime};base64,${image.data_base64}`} alt={image.name} />
              <figcaption>{image.name}</figcaption>
              <button
                type="button"
                disabled={pending || reading}
                aria-label={`${image.name} 첨부 제거`}
                onClick={() => onChange({ ...draft, images: draft.images.filter((_, i) => i !== index) })}
              >
                제거
              </button>
            </figure>
          ))}
        </div>
      )}
      <div className="composer-actions">
        <label className="upload-button">
          이미지 추가
          <input
            aria-label="이미지 첨부"
            type="file"
            accept="image/png,image/jpeg,image/webp"
            multiple
            disabled={!imagesAllowed || pending || reading}
            onChange={(event) => {
              void addImages(Array.from(event.target.files ?? []));
              event.target.value = "";
            }}
          />
        </label>
        <span className="muted">
          {imagesAllowed ? "PNG·JPEG·WebP · 최대 3개 · 개당 2 MiB / 합계 4 MiB" : "이 연결은 텍스트 입력만 지원합니다."}
        </span>
        <button type="submit" disabled={!ready || busy || pending || reading || !draft.text.trim()}>
          {pending ? "전송 중…" : "전송"}
        </button>
      </div>
      {busy && <p className="muted">실행 중에는 다음 내용을 작성해둘 수 있습니다. 현재 턴이 끝나면 전송하세요.</p>}
      {reading && <p role="status">이미지를 준비하는 중…</p>}
      {error && (
        <p className="error" role="alert">
          {error}
        </p>
      )}
    </form>
  );
}
