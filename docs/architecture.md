# Monochrome 구조 (Phase 2 기준)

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

지금 있는 요청: `ping`, `daemon_info`, `list_agents`. 기능을 붙일 때마다 `Request`·`ResponseBody`에 추가한다.

`cargo test`를 실행하면 ts-rs가 `app/src/shared/*.ts`를 다시 만든다. Rust 타입을 바꾸고 테스트를 돌리지 않으면 TypeScript 타입이 낡는다. test 워크트리에서 테스트 뒤 `git status`가 깨끗한지로 확인한다.

## 데이터 폴더

우선순위: `--data-dir` → 환경변수 `MONOCHROME_HOME` → OS 기본 폴더(Windows: `%APPDATA%\Monochrome`).

```
<데이터 폴더>/
  config.toml          데몬 설정 (포트, 로그 수준). 없으면 기본값으로 만든다
  monochrome.db        SQLite (WAL)
  logs/daemon.log.<날짜>
```

개발할 때는 C 드라이브를 쓰지 않도록 `MONOCHROME_HOME=D:\Monochrome\data`로 실행한다.

`config.toml`은 데몬 자체의 동작만 담는다. 화면에서 바꾸는 사용자 설정은 데이터베이스의 `settings` 테이블에 둔다.

## SQLite 스키마 (버전 1)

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
