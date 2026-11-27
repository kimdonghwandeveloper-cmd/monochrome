import { useEffect, useRef } from "react";
import { Terminal } from "@xterm/xterm";
import { FitAddon } from "@xterm/addon-fit";
import "@xterm/xterm/css/xterm.css";
import type { TerminalEntry } from "../shared/TerminalEntry";
import { terminalLine } from "./terminalState";

/** 입력은 하단 작성창에서 받고 실행 출력만 xterm에 안전하게 표시한다. */
export default function TerminalOutput({ entries, follow }: { entries: TerminalEntry[]; follow: boolean }) {
  const host = useRef<HTMLDivElement>(null);
  const term = useRef<Terminal | null>(null);
  const written = useRef<number[]>([]);
  useEffect(() => {
    if (!host.current) return;
    const terminal = new Terminal({
      disableStdin: true,
      convertEol: true,
      screenReaderMode: true,
      scrollback: 5000,
      fontSize: 13,
      fontFamily: 'Consolas, "Malgun Gothic", monospace',
      theme: { background: "#0e0f11", foreground: "#e6e8eb" },
    });
    const fit = new FitAddon();
    terminal.loadAddon(fit);
    terminal.open(host.current);
    term.current = terminal;
    /** 영역 크기가 유효할 때만 터미널 열·행 수를 맞춘다. */
    const resize = () => {
      if (host.current && host.current.clientWidth > 0 && host.current.clientHeight > 0) fit.fit();
    };
    const observer = new ResizeObserver(resize);
    observer.observe(host.current);
    resize();
    return () => {
      observer.disconnect();
      terminal.dispose();
      term.current = null;
      written.current = [];
    };
  }, []);
  useEffect(() => {
    const terminal = term.current;
    if (!terminal) return;
    const old = written.current;
    const append = old.length <= entries.length && old.every((id, index) => entries[index]?.id === id);
    const position = terminal.buffer.active.viewportY;
    if (!append) terminal.reset();
    const text = entries
      .slice(append ? old.length : 0)
      .map(terminalLine)
      .join("");
    written.current = entries.map((entry) => entry.id);
    if (text)
      terminal.write(text, () => {
        if (follow) terminal.scrollToBottom();
        else terminal.scrollToLine(position);
      });
    else if (follow) terminal.scrollToBottom();
  }, [entries, follow]);
  return <div className="terminal-output" ref={host} role="region" aria-label="에이전트 실행 출력" />;
}
