# Monochrome 구조 (Phase 2 기반, Phase 3 확장)

> 작성일: 2026-11-26

## 저장소 구조

```
Cargo.toml            Cargo workspace (shared, daemon, app/src-tauri)
shared/               데몬과 화면이 주고받는 메시지 형식 (Rust 타입 → TypeScript 자동 생성)
daemon/               핵심 로직 데몬 (설정, 로그, SQLite, 로컬 서버)
app/                  화면 (Vite + React + TypeScript)
  src/shared/         shared/ 에서 생성된 TypeScript 타입 (직접 고치지 않음)
  src-tauri/          Tauri 앱 (창을 띄우고 데몬을 실행·정리)
spikes/               Phase 1 기술 검증 코드 (workspace에서 제외)
docs/                 문서
```

## 프로세스 구조

```
┌───────────────── Tauri 앱 (monochrome-app) ─────────────────┐
│  Rust 쪽: 데몬 실행·정리, daemon_connection 명령            │
│  화면(WebView): React                                       │
└──────┬──────────────────────────────────────┬───────────────┘
       │ ① 실행 (--watch-stdin)               │ ③ WebSocket
       │ ② stdout 한 줄: 포트·토큰            │ ws://127.0.0.1:<port>/ws?token=…
       ▼                                      ▼
┌──────────────────── 데몬 (monochrome-daemon) ───────────────┐
│  로컬 서버(axum)  ·  SQLite(rusqlite)  ·  설정·로그        │
└─────────────────────────────────────────────────────────────┘
```

1. 앱이 시작하면 앱 실행 파일 옆의 `monochrome-daemon`을 `--watch-stdin`으로 실행한다 (`MONOCHROME_DAEMON_PATH`로 위치를 바꿀 수 있다).
2. 데몬은 준비가 끝나면 stdout에 `{"event":"ready","port":…,"token":…,"version":…}` 한 줄을 쓴다. 로그는 stdout에 쓰지 않는다.
3. 화면은 Tauri 명령 `daemon_connection`으로 포트와 토큰을 받아 데몬에 직접 WebSocket으로 연결한다.
4. 앱이 끝나면 데몬의 stdin을 닫는다. 데몬은 stdin이 닫히면 스스로 종료한다. 3초 안에 끝나지 않으면 앱이 강제로 끝낸다.
5. 앱이 비정상 종료되어도 OS가 stdin 파이프를 닫으므로 데몬은 스스로 종료한다.

## 2-3 결정: 데몬과 화면 사이 통신은 로컬 WebSocket

| | 로컬 WebSocket (채택) | Tauri IPC |
| --- | --- | --- |
| 데몬이 별도 프로세스일 때 | 화면이 데몬에 바로 연결 | IPC는 화면 ↔ Tauri Rust 사이만 연결한다. 데몬까지 가려면 Tauri가 중계해야 한다 |
| 화면 프레임워크를 바꿀 때 | 그대로 쓴다 (계획의 "핵심 로직은 그대로 유지") | Tauri에 묶인다 |
| 훅 수신 (1-6) | 같은 HTTP 서버에 경로만 추가 | 별도 HTTP 서버가 필요하다 |
| 데몬이 먼저 보내는 알림 | WebSocket으로 바로 보냄 | 중계 코드가 필요하다 |

Tauri IPC는 데몬의 포트와 토큰을 화면에 넘기는 `daemon_connection` 명령 하나에만 쓴다.

### 보안

- 서버는 127.0.0.1에만 연다.
- `/ws`는 데몬을 실행할 때마다 새로 만드는 32바이트 토큰이 있어야 연결된다. 토큰은 stdout으로 앱에만 전달되고 파일에 쓰지 않는다. 틀리면 401.
- 다른 웹 페이지가 포트를 알아내도 토큰 없이는 연결할 수 없다. `Origin` 검사는 아직 하지 않는다.
- 화면의 CSP는 `connect-src`를 `ws://127.0.0.1:*`(데몬)와 `ws://localhost:1420`(개발 서버)로 제한한다.
- `/health`는 토큰 없이 `ok`만 돌려준다.

### 메시지 형식

기준은 `shared/src/lib.rs`다. 예:

```json
// 화면 → 데몬
{"id": 1, "request": {"method": "ping"}}
// 데몬 → 화면
{"type": "response", "id": 1, "body": {"kind": "pong"}}
{"type": "error", "id": null, "code": "bad_request", "message": "…"}
{"type": "event", "event": {"kind": "connected", "version": "0.1.0"}}
```

Phase 2 기본 요청은 `ping`, `daemon_info`, `list_agents`다. Phase 3에서는 `detect_agents`, `list_integrations`, `add_agent`, `update_agent`, `delete_agent`, `send_prompt`, `stop_agent`, `resolve_approval`, `agent_history`, `set_agent_icon`을 추가했다. 통신 형식은 `shared/src/lib.rs`와 `shared/src/agents.rs`를 기준으로 한다.

`cargo test`를 실행하면 ts-rs가 `app/src/shared/*.ts`를 다시 만든다. Rust 타입을 바꾸고 테스트를 돌리지 않으면 TypeScript 타입이 낡는다. test 워크트리에서 테스트 뒤 `git status`가 깨끗한지로 확인한다.

## 데이터 폴더

우선순위: `--data-dir` → 환경변수 `MONOCHROME_HOME` → OS 기본 폴더(Windows: `%APPDATA%\Monochrome`).

```
<데이터 폴더>/
  config.toml          데몬 설정 (포트, 로그 수준). 없으면 기본값으로 만든다
  monochrome.db        SQLite (WAL)
  logs/daemon.log.<날짜>
  icons/               업로드한 PNG·JPEG·WebP (최대 2 MiB)
  runtime/             앱 전용 MCP·HTTP 훅 설정 (인증 토큰은 파일에 기록하지 않음)
```

개발할 때는 C 드라이브를 쓰지 않도록 `MONOCHROME_HOME=D:\Monochrome\data`로 실행한다.

`config.toml`은 데몬 자체의 동작만 담는다. 화면에서 바꾸는 사용자 설정은 데이터베이스의 `settings` 테이블에 둔다.

## SQLite 스키마 (버전 2)

`daemon/src/db.rs`의 `MIGRATIONS`가 기준이다. 버전은 `PRAGMA user_version`에 기록하고, 데몬보다 새 버전의 데이터베이스는 열지 않는다. 시각은 모두 Unix 밀리초다.

| 테이블 | 내용 | 관련 계획 |
| --- | --- | --- |
| `agents` | 등록된 에이전트. 종류(`claude`·`codex`·`gemini`·`ollama`·`custom`), 사용자 정의 명령, 고급 설정(JSON: 역할·권한·사용 도구 등) | 3-1, 3-7 |
| `sessions` | CLI 세션 하나. CLI가 준 세션 id(`session_id`/`thread_id`)를 함께 저장 | 3-3, 3-4, 5-3 |
| `tasks` | 작업 보드의 작업. 상태 4종, 담당 에이전트, 인계 노트 | 4-4, 5-4 |
| `messages` | 에이전트 간 메시지. 보낸 이·받는 이는 에이전트 id 또는 `user` | 5-1, 5-2 |
| `notifications` | 알림 4종(`approval`·`input`·`done`·`error`), 읽음·처리 시각 | 7-1, 7-5 |
| `usage_snapshots` | 사용량 기록. 창 이름과 창 길이(분)를 함께 저장 (창 구성이 계정마다 다름) | 6-1 |
| `settings` | 사용자 설정 (키-JSON 값) | 7-6 등 |
| `agent_events` | 세션에 속한 공통 이벤트: 지시·응답·승인·도구·한도·토큰·턴 종료 | 3-1, 3-3, 3-4 |

## Phase 3 런타임

`daemon/src/agents/`가 CLI 자동 감지, 프로토콜 변환, 프로세스 실행을 담당한다. 화면은 WebSocket으로만 에이전트를 다루며, Tauri 명령은 추가하지 않았다. Claude와 Codex app-server는 에이전트별 프로세스를 유지하고, 사용자 정의 명령과 Codex exec 대안은 지시마다 실행한다. Ollama는 데몬에서 고정 loopback HTTP 주소로 요청하며 프록시를 사용하지 않는다.

외부 세션 id는 `sessions.external_session_id`에 저장한다. 프로세스를 중지한 뒤 다음 지시를 보내면 Claude는 `--resume`, Codex는 `thread/resume`으로 이어 실행한다. 작업 폴더가 바뀌면 새 내부 세션을 만든다. 이벤트·세션 상태·승인 알림·한도는 한 SQLite 트랜잭션에 기록한 뒤 화면에 전파한다. 비정상 종료로 남은 실행 상태는 다음 시작 시 `stopped` 이벤트로 복구한다.

Claude의 기본 승인 통로는 stdio다. 설정에서 HTTP 훅 대안을 선택하면 `/hooks/claude/{agent_id}`로 `PermissionRequest`를 받는다. 훅은 WebSocket 토큰과 다른 전용 토큰을 `Authorization: Bearer ...` 헤더로 보낸다. 토큰은 자식 환경변수에서만 읽으며, 사용자 설정 파일은 수정하지 않는다. 훅의 세션 id를 검증하고, 사용자 응답이 120초 안에 없거나 프로세스가 종료되면 거부한다.

Windows에서는 CLI를 전용 Job에 배정해 CLI와 그 자식 셸을 함께 정리한다. `.exe`를 PATH 전체에서 먼저 찾고, `.cmd`만 있으면 검증된 인자를 `cmd /d /s /c`로 실행한다. `.cmd` 인자에 셸 확장 문자가 있으면 실행을 거부한다. 사용자 정의 명령은 실행 파일과 인자 배열로 받아 `{prompt}`를 인자 안에서 치환하며, `.cmd`·`.bat` 직접 등록은 거부한다. 사용자가 지정한 프로그램 자체의 권한·명령 해석은 그 프로그램의 설정을 따른다.

`cargo run -p monochrome-shared --example export_types`로 테스트 없이 TypeScript 타입을 생성할 수도 있다. 최종 검증은 계속 test 워크트리에서 `cargo test` 후 변경이 없는지 확인한다. Phase 3 검증 범위와 남은 제한은 [검토 기록](phase3-review.md)을 참고한다.

## 개발 실행

```powershell
# 1. 화면 패키지 설치 (npm 캐시를 D 드라이브로)
cd app
$env:npm_config_cache = 'D:\Monochrome\npm-cache'
npm ci

# 2. 데몬과 앱 빌드 (앱은 같은 target 폴더의 데몬을 실행한다)
cd ..
cargo build

# 3. 실행 (데이터는 D 드라이브)
$env:MONOCHROME_HOME = 'D:\Monochrome\data'
cd app
npm run tauri dev
```

`npm run tauri dev`는 앱만 다시 빌드한다. 데몬 코드를 고쳤으면 `cargo build -p monochrome-daemon`을 먼저 실행한다.

## 아직 하지 않은 것

- 배포용 빌드에서 데몬을 함께 넣는 방법 (Tauri `externalBin` 사이드카) — Phase 8
- WebSocket `Origin` 검사
- 화면 자동 테스트 (지금은 `npm run build`의 타입 검사만)
- 임시 아이콘 (`app/src-tauri/icons/icon.ico`)
