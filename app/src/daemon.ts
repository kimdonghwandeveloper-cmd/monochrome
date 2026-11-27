// 데몬 연결: Tauri에서 포트와 토큰을 받아 WebSocket으로 연결하고 요청/응답을 짝지어 준다.
// 통신 형식은 shared/ 의 타입(Rust에서 생성)을 그대로 쓴다.

import { invoke, isTauri } from "@tauri-apps/api/core";
import { useEffect, useState } from "react";
import type { ClientMessage } from "./shared/ClientMessage";
import type { DaemonEvent } from "./shared/DaemonEvent";
import type { Request } from "./shared/Request";
import type { ResponseBody } from "./shared/ResponseBody";
import type { ServerMessage } from "./shared/ServerMessage";

/** Tauri 명령 `daemon_connection`이 돌려주는 값 */
type DaemonConnection = { port: number; token: string };

/** 연결 상태 */
export type ConnectionState =
  { status: "connecting" } | { status: "connected"; version: string } | { status: "disconnected"; reason: string };

type Pending = { resolve: (body: ResponseBody) => void; reject: (error: Error) => void };

/** 요청을 보낸 뒤 응답을 기다리는 최대 시간 */
const REQUEST_TIMEOUT_MS = 30_000;
/** 연결이 끊겼을 때 다시 연결하기까지 기다리는 시간 */
const RECONNECT_DELAY_MS = 2_000;

/** 데몬 연결 하나를 관리한다 (앱 전체에서 하나만 쓴다) */
class DaemonClient {
  private socket: WebSocket | null = null;
  private nextId = 1;
  private pending = new Map<number, Pending>();
  private listeners = new Set<(state: ConnectionState) => void>();
  private eventListeners = new Set<(event: DaemonEvent) => void>();
  private started = false;
  state: ConnectionState = { status: "connecting" };

  /** 처음 한 번만 연결을 시작한다 */
  start() {
    if (this.started) return;
    this.started = true;
    void this.connect();
  }

  /** Tauri에서 연결 정보를 받아 WebSocket을 연다. 실패하면 잠시 뒤 다시 시도한다 */
  private async connect() {
    if (!isTauri()) {
      this.setState({ status: "disconnected", reason: "Tauri 앱 안에서만 데몬에 연결할 수 있습니다" });
      return;
    }
    this.setState({ status: "connecting" });
    let info: DaemonConnection;
    try {
      info = await invoke<DaemonConnection>("daemon_connection");
    } catch (error) {
      this.setState({ status: "disconnected", reason: String(error) });
      return; // 데몬이 아예 실행되지 않은 경우는 다시 시도해도 같으므로 멈춘다
    }

    const socket = new WebSocket(`ws://127.0.0.1:${info.port}/ws?token=${info.token}`);
    this.socket = socket;
    socket.onmessage = (event) => this.handleMessage(String(event.data));
    socket.onclose = () => {
      this.socket = null;
      this.failPending("데몬 연결이 끊겼습니다");
      this.setState({ status: "disconnected", reason: "데몬 연결이 끊겼습니다. 다시 연결하는 중…" });
      setTimeout(() => void this.connect(), RECONNECT_DELAY_MS);
    };
  }

  /** 서버 메시지 하나를 처리한다: 응답은 기다리던 요청에, 알림은 구독자에게 넘긴다 */
  private handleMessage(text: string) {
    let message: ServerMessage;
    try {
      message = JSON.parse(text) as ServerMessage;
    } catch {
      console.error("데몬 메시지를 읽지 못함", text);
      return;
    }
    switch (message.type) {
      case "response":
        this.settle(message.id, (p) => p.resolve(message.body));
        break;
      case "error":
        if (message.id !== null) {
          this.settle(message.id, (p) => p.reject(new Error(message.message)));
        } else {
          console.error("데몬 오류", message.message);
        }
        break;
      case "event":
        if (message.event.kind === "connected") {
          this.setState({ status: "connected", version: message.event.version });
        }
        this.eventListeners.forEach((listener) => listener(message.event));
        break;
    }
  }

  /** 기다리던 요청을 찾아 결과를 넘기고 목록에서 지운다 */
  private settle(id: number, apply: (pending: Pending) => void) {
    const pending = this.pending.get(id);
    if (!pending) return;
    this.pending.delete(id);
    apply(pending);
  }

  /** 기다리던 요청을 모두 실패로 끝낸다 */
  private failPending(reason: string) {
    this.pending.forEach((p) => p.reject(new Error(reason)));
    this.pending.clear();
  }

  /** 연결 상태를 바꾸고 구독자에게 알린다 */
  private setState(state: ConnectionState) {
    this.state = state;
    this.listeners.forEach((listener) => listener(state));
  }

  /** 요청을 보내고 응답을 기다린다 */
  request(request: Request): Promise<ResponseBody> {
    const socket = this.socket;
    if (!socket || socket.readyState !== WebSocket.OPEN) {
      return Promise.reject(new Error("데몬에 연결되어 있지 않습니다"));
    }
    const id = this.nextId++;
    const message: ClientMessage = { id, request };
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => {
        this.settle(id, (p) => p.reject(new Error("데몬 응답 시간 초과")));
      }, REQUEST_TIMEOUT_MS);
      this.pending.set(id, {
        resolve: (body) => {
          clearTimeout(timer);
          resolve(body);
        },
        reject: (error) => {
          clearTimeout(timer);
          reject(error);
        },
      });
      socket.send(JSON.stringify(message));
    });
  }

  /** 연결 상태 변화를 구독한다. 돌려받은 함수를 부르면 구독을 끊는다 */
  subscribe(listener: (state: ConnectionState) => void): () => void {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  }

  /** 세션 이벤트와 연결 목록 변경을 구독한다 */
  subscribeEvents(listener: (event: DaemonEvent) => void): () => void {
    this.eventListeners.add(listener);
    return () => {
      this.eventListeners.delete(listener);
    };
  }
}

/** 앱 전체에서 쓰는 데몬 연결 */
export const daemon = new DaemonClient();

/** 현재 연결 상태를 React 상태로 돌려준다 */
export function useConnectionState(): ConnectionState {
  const [state, setState] = useState(daemon.state);
  useEffect(() => {
    daemon.start();
    setState(daemon.state);
    return daemon.subscribe(setState);
  }, []);
  return state;
}

/** 연결되면 요청을 한 번 보내 결과를 돌려준다 (연결이 다시 되면 다시 보낸다) */
export function useDaemonRequest<T>(
  request: Request,
  pick: (body: ResponseBody) => T | undefined,
): { data?: T; error?: string } {
  const connection = useConnectionState();
  const [result, setResult] = useState<{ data?: T; error?: string }>({});
  const method = request.method;
  useEffect(() => {
    if (connection.status !== "connected") return;
    let cancelled = false;
    daemon
      .request(request)
      .then((body) => {
        if (cancelled) return;
        const data = pick(body);
        setResult(data === undefined ? { error: `예상하지 못한 응답: ${body.kind}` } : { data });
      })
      .catch((error: Error) => !cancelled && setResult({ error: error.message }));
    return () => {
      cancelled = true;
    };
    // 요청 종류와 연결 상태가 바뀔 때만 다시 보낸다 (request·pick 객체는 매번 새로 만들어지므로 넣지 않는다)
  }, [method, connection.status]);
  return result;
}
