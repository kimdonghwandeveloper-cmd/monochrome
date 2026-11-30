# Monochrome — 개발 계획 (PLAN.md)

> 작성일: 2026-11-25 대상: 개인용 에이전트 오케스트레이션 데스크톱 앱 (Claude Code, Codex, Hermes Agent, Ollama 등)

---

## 개요

### 목표

- 여러 코딩 에이전트를 한 화면에서 실행·관리한다.
- 에이전트끼리 메시지를 주고받으며 작업을 인계할 수 있게 한다.
- 각 에이전트의 사용량 한도와 초기화 시각을 보여준다.
- 작업 완료, 승인 요청, 입력 대기가 생기면 알림을 띄운다.

### 차별점 (집중할 부분)

1. 사용량 한도를 보고 작업을 배분하는 기능
   - 95%에 닿으면 다른 에이전트에게 인계한다.
   - 한도가 초기화되면 멈춘 작업을 자동으로 재개한다.
2. 실행, 대화, 승인, 한도, 알림을 한 화면에서 다룬다.

### 기술 스택


| 영역       | 선택                                 | 비고                                |
| -------- | ---------------------------------- | --------------------------------- |
| 핵심 로직    | Rust 데몬 (별도 프로세스)                  | 화면 프레임워크를 바꿔도 핵심 로직은 그대로 유지       |
| 화면       | Tauri 2 + TypeScript + React       | 터미널 화면은 xterm.js                  |
| 비동기 처리   | tokio                              |                                   |
| 터미널 프로세스 | portable-pty                       | 대화형 CLI 실행용                       |
| 저장소      | SQLite (rusqlite 또는 sqlx)          | 세션, 메시지, 알림, 사용량 기록               |
| 훅 수신     | 로컬 HTTP 서버 (127.0.0.1)             | Claude Code와 Codex의 훅이 이벤트를 보내는 곳 |
| 알림       | tauri-plugin-notification 2.6.0 이상 | 1-4 검증 결과에 따라 OS별 직접 구현 여부를 정함    |


### 지켜야 할 규칙 (Claude 구독 연결)

- Claude 구독 계정은 수정하지 않은 공식 `claude` CLI에 로그인해서만 사용한다. 앱은 그 CLI를 실행할 뿐이다.
- 하면 안 되는 것:
  - 구독(OAuth) 토큰을 꺼내 앱이 직접 API를 호출하는 것
  - Agent SDK에 구독 토큰을 넣어 쓰는 것
  - 앱 안에 Claude 로그인 화면을 따로 만드는 것
- 정책이 바뀔 때를 대비해, 연동 설정에 "구독 / API 키" 전환 옵션을 남겨 둔다.

---

## Phase 1 — 기술 검증

본격적인 개발 전에, 막힐 수 있는 부분을 작은 프로토타입으로 먼저 확인한다.

- **1-1. Claude Code 실행과 출력 읽기**
  - `claude -p --output-format stream-json`을 Rust에서 실행해 출력 이벤트(메시지, 도구 호출, 종료)를 읽는다.
  - 세션을 이어서 실행할 수 있는지 확인한다(`--resume`). 이 기능은 Phase 5에서 쉬고 있는 에이전트를 깨울 때 필요하다.
- **1-2. Codex CLI 실행과 출력 읽기**
  - 비대화형 실행과 JSON 출력 옵션이 있는지, 형식이 어떤지 확인한다.
  - 세션 이어서 실행하기와 승인 요청 이벤트가 스트림에 나오는지 확인한다.
- **1-3. 사용량 읽기**
  - Claude Code: statusLine의 `rate_limits` 값, 또는 `/usage` 출력에서 5시간·주간 사용률과 초기화 시각을 읽는다.
  - Codex: `/status` 결과나 내부 사용량 API에서 `used_percent`와 `reset_at`을 읽는다. 공식 공개 API가 아니므로 바뀔 수 있다는 점을 기록해 둔다.
- **1-4. Tauri 알림 클릭 처리 검증 (Windows)**
  - tauri-plugin-notification 2.6.0 이상에서 알림을 클릭하면 `onAction`(Rust는 `Notification::on_action`)이 호출되는지 확인한다.
  - 알림 안의 버튼(승인/거부)이 데스크톱에서 동작하는지 확인한다.
  - 결과를 OS별로 표에 기록한다. 안 되는 OS가 있으면 7-4를 진행한다.
- **1-5. 에이전트 간 메시지 방식 결정**
  - 후보 1: agmsg (로컬 SQLite 공유)
  - 후보 2: Patchcord (MCP 메시지 통로)
  - 후보 3: 직접 만든 MCP 서버
  - Claude ↔ Codex 메시지 왕복을 실제로 해 보고 하나를 고른다. 라이선스와 지원 버전도 확인한다.
- **1-6. 훅 수신 확인**
  - Claude Code(`Stop`, `Notification`)와 Codex(`notify`, `hooks.json`)의 훅이 로컬 HTTP로 이벤트를 보내는지 확인한다.
  - Codex는 notify와 hooks.json의 Stop이 같은 이벤트로 중복 발동할 수 있으므로 둘 중 하나만 쓴다.

**완료 기준:** 1-1 \~ 1-6 결과를 `docs/spike-results.md`에 정리하고, 안 되는 항목의 대안을 정한다.

**결과 (2026-11-26):** Windows 기준으로 막힌 항목 없음. 자세한 내용과 결정은 `docs/spike-results.md` 참고.

---

## Phase 2 — 프로젝트 기반

- **2-1.** 저장소 구조를 만든다: `daemon/`(Rust), `app/`(Tauri + React), `shared/`(타입 정의).
- **2-2.** Rust 데몬의 기본 구조를 만든다: tokio 런타임, 설정 파일, 로그.
- **2-3.** 데몬과 화면 사이 통신 방식을 정한다. 로컬 WebSocket 또는 Tauri IPC.
  - 결정: 로컬 WebSocket(127.0.0.1, 실행마다 새 토큰). 이유와 형식은 `docs/architecture.md` 참고.
- **2-4.** SQLite 스키마를 만든다.
  - 테이블: agents, sessions, tasks, messages, notifications, usage_snapshots, settings
- **2-5.** Tauri 앱 기본 틀을 만든다: 사이드바, 라우팅, 다크 테마.
  - 디자인 기준 화면: 작업 현황, 사용량·한도, 연동, 에이전트 추가, 알림
- **2-6.** 앱 실행 시 데몬을 자동으로 띄우고, 앱 종료 시 데몬을 정리한다.

---

## Phase 3 — 에이전트 연동

진행 순서: 3-1 → 3-2 → 3-3 → 3-4 → 3-8 → 3-7 → 3-6 → 3-9. Claude·Codex를 먼저 끝까지 연결한다. Hermes와 Gemini는 보류한다(맨 아래 "보류 항목").

- **3-1. 에이전트 어댑터 인터페이스**
  - 어댑터는 데몬 안에 둔다. 화면은 데몬의 WebSocket(Phase 2)으로만 에이전트를 다룬다.
  - 공통 동작: 실행, 중지, 메시지 보내기, 이벤트 스트림, 사용량 조회, 세션 재개
  - 실행 방식이 두 가지다. 인터페이스는 둘 다 담을 수 있어야 한다.
    - 계속 떠 있는 프로세스와 대화: Claude(stream-json 입력), Codex(`app-server`)
    - 지시마다 한 번 실행: Codex `exec --json`(대안), 사용자 정의 에이전트
  - CLI마다 다른 이벤트를 공통 이벤트로 바꾼다: 메시지, 도구 실행, 승인 요청, 사용량, 턴 완료, 오류. 이 공통 이벤트를 `shared`의 메시지 형식에 추가해 화면으로 보낸다.
  - 세션은 `sessions` 테이블에 저장하고, CLI가 준 세션 id(`session_id`/`thread_id`)로 이어서 실행한다.
  - 사용자 설정 파일(`~/.claude`, `~/.codex`)은 고치지 않는다. 훅·MCP 등 필요한 설정은 실행 인자로 넘긴다.
  - 에이전트별 고급 설정(`agents.settings_json`)에서 사용 도구를 추가할 수 있게 한다.
  - 테스트: Phase 1에서 받아 둔 실제 출력(JSONL)을 테스트 자료로 써서, CLI를 실행하지 않고 해석 코드를 검증한다. 실제 CLI 실행은 사용량이 들므로 자동 테스트에 넣지 않고, 단계마다 직접 한 번 확인한다.
- **3-2. CLI 자동 감지**
  - PATH에서 설치된 CLI를 찾고 버전을 기록한다(8-2 버전 호환 표에 씀). 검증한 버전: Claude Code 2.1.312, Codex 0.163.0.
  - Windows에서는 같은 이름이 여러 개 있을 수 있다(이 PC: `codex.exe`와 npm의 `codex.cmd`). `.exe`를 우선하고, `.cmd`만 있으면 `cmd /c`로 실행한다.
  - 로그인 상태 확인: Claude는 `claude auth status`(JSON의 `loggedIn`), Codex는 `codex login status`.
  - 로그인이 안 되어 있으면 앱 안에서 로그인하지 않는다(구독 규칙). 공식 CLI에서 로그인하는 방법만 안내한다.
- **3-3. Claude Code 어댑터**
  - `claude -p --input-format stream-json --output-format stream-json --verbose`로 실행하고, `--resume`으로 이어서 실행한다.
  - 사용자 설정을 읽지 않는다: `--setting-sources project --strict-mcp-config --mcp-config <앱 전용 파일>`
    - `project`는 작업 폴더의 `.claude/` 설정을 읽는다. 작업하는 저장소에 훅이 들어 있으면 그대로 실행되므로, 작업 폴더를 정할 때 이 점을 화면에 알린다.
  - 기본 도구는 `Bash, Read, Edit, Write, Glob, Grep` 6개(`--tools`). 토큰 비용 때문이다(1-1 추가 검증: 약 79% 감소). 실제 작업에서의 토큰 사용량을 이 단계에서 측정한다.
  - 승인 요청은 `--permission-mode manual --permission-prompt-tool stdio`의 `control_request`로 받는다. 이 방식이 깨질 때를 대비해 `PermissionRequest` 훅을 대안으로 둔다.
    - 훅은 데몬의 HTTP 서버로 받는다. 훅 요청에 토큰을 실어 보내는 방법은 이 단계에서 확인한다.
  - 사용량: 스트림의 `rate_limit_event`를 `usage_snapshots`에 저장한다.
  - 중지: 실행 중인 턴만 멈추는 방법(`control_request`의 중단 요청 등)을 확인한다. 안 되면 프로세스를 끝내고 다음 지시 때 `--resume`으로 잇는다.
- **3-4. Codex 어댑터**
  - `codex app-server`(stdio JSON-RPC)를 기본으로 한다. 승인 요청과 사용량 조회가 여기에만 있다.
    - 에이전트마다 `app-server` 프로세스 하나를 띄우고, 세션은 그 안의 스레드(`thread/start`, `thread/resume`)로 다룬다.
    - 중지는 `turn/interrupt`로 한다.
  - `app-server`는 experimental이므로 `codex exec --json`을 대안으로 유지한다(승인 요청 없음).
  - Codex 훅과 `notify`는 쓰지 않는다. 완료·도구 실행·승인 이벤트는 `app-server`에서 받는다.
  - 사용자 설정은 그대로 둔다. 앱이 실행한 세션에서 사용자의 기존 훅(Orca 등)이 함께 도는 것은 허용한다.
  - 승인과 샌드박스는 별개다. 에이전트 권한 설정에 샌드박스(`read-only`/`workspace-write`)를 함께 둔다.
  - 사용량: `account/rateLimits/read`를 1분마다 조회해 `usage_snapshots`에 저장한다.
  - Windows에서 명령 출력의 한글이 깨져서 온다(CP949). 표시하기 전에 바로잡는 방법을 이 단계에서 정한다.
- **3-5. (보류) Hermes Agent 어댑터** — 사용자의 Hermes 서버 구축 이후로 미룬다. 내용은 맨 아래 "보류 항목".
- **3-6. Ollama 어댑터** (로컬 HTTP API 사용)
  - `http://127.0.0.1:11434`의 API로 대화한다. 파일 수정·명령 실행 같은 도구가 없으므로 요약·검토 같은 대화용 역할로 쓴다.
  - 로컬 실행이라 사용량 한도가 없다. 한도 정책(6-4)에서는 "한도 없음"으로 다룬다.
  - 모델이 하나도 없으면 연결할 때 안내한다. **모델은 기본적으로 C 드라이브(`~\.ollama\models`)에 받아지므로**, 받기 전에 Ollama의 `OLLAMA_MODELS`를 D 드라이브로 바꾸도록 안내한다.
- **3-7. 사용자 정의 에이전트**
  - 실행 명령 템플릿(`{prompt}` 자리 치환)으로 등록한다.
  - 명령은 셸 문자열로 만들지 않고 인자 목록으로 나눠 실행한다. 프롬프트에 따옴표나 `&` 같은 글자가 있어도 다른 명령이 실행되지 않게 하기 위함이다.
  - 출력은 일반 글자로만 받는다. 승인 요청과 사용량은 없다(사용량 출처: 없음).
  - 고급 설정: 역할, 권한, 사용 도구, 작업 디렉터리, 사용량 출처
- **3-8. 화면**
  - 연동 화면: 연결된 에이전트만 표시. 각 에이전트의 고급 설정(역할, 권한, 사용 도구, 작업 폴더, Codex 샌드박스)을 여기서 바꾼다.
  - 에이전트 추가 화면: 고르기 → 자동 확인(3-2: 설치·버전·로그인) → 버튼 하나로 연결
  - 화면에 필요한 요청(에이전트 추가·수정·삭제, CLI 감지 결과 등)을 `shared`의 메시지 형식에 추가한다.
- **3-9. 에이전트 아이콘**
  - 아이콘 지정(이미지 업로드)과 기본 이니셜 표시를 지원한다.
  - 올린 이미지는 데이터 폴더의 `icons/`에 저장하고 경로를 `agents.icon_path`에 둔다.

**완료 기준:** 화면에서 Claude Code와 Codex를 추가하고, 각각 지시를 한 번 보내 결과·승인 요청·사용량이 데이터베이스에 기록된다.

**진행 기록 (2026-11-26, 사용자 검토 대기):** `feature/phase3-agent-integration`에서 3-1~3-4, 3-6~3-9를 구현했다. Claude·Codex 화면 등록·지시·응답과 별도 승인·재개 검증 결과는 `docs/phase3-review.md`에 기록했다. Ollama는 설치된 모델이 없어 실제 대화가 미검증이며, Hermes·Gemini 보류 상태는 유지한다. 완료 판정과 main 병합은 사용자 확인 전까지 보류한다.

**보류 항목**

- **Hermes Agent 어댑터 (3-5):** 사용자의 Hermes 서버 구축 이후에 연동한다. 사전 검증 결과(`docs/spike-results.md`의 "추가 검증: Hermes")와 그때 정한 방향은 아래와 같다.
  - `hermes acp`로 실행하고 ACP(Agent Client Protocol, stdio JSON-RPC)로 대화한다. 검증한 버전: Hermes Agent 0.23.4.
    - 흐름: `initialize` → `session/new`(또는 `session/load`·`session/resume`) → `session/prompt`. 진행 상황은 `session/update` 알림으로 온다.
    - ACP는 표준 프로토콜이므로 어댑터를 ACP 공통으로 만든다. 다른 ACP 지원 에이전트도 같은 어댑터로 붙일 수 있게 한다.
  - 승인: 파일 편집은 `session/request_permission`으로 온다(확인). 앱의 승인 대기열(4-5)로 보낸다.
  - **주의: 셸 명령은 Hermes 자체 규칙으로 결정된다.** Hermes는 위험한 명령(`rm -rf`, `bash -c` 등)만 승인을 묻고 일반 명령은 묻지 않는다. 검증에서 편집을 두 번 거부하자 모델이 셸 명령으로 같은 파일을 만들었다. 위험한 명령의 승인 요청이 ACP로 오는지는 확인하지 못했다.
    - 대응: 이 단계에서 ACP 모드의 터미널 도구를 끄거나 승인을 받게 하는 Hermes 설정을 찾는다. 찾지 못하면 연동 화면에 "셸 명령은 승인 없이 실행될 수 있음"을 표시한다.
  - 도구 실행 상태(`tool_call_update`의 `status`)가 실제 결과와 다르게 올 수 있다(검증에서 성공한 명령도 `failed`). 상태 값만으로 결과를 판단하지 않는다.
  - 모델은 Hermes 설정을 따른다(이 PC: 로컬 llama.cpp 모델). 앱은 사용자의 Hermes 설정 파일을 고치지 않는다. 모델 선택은 ACP의 설정 옵션으로 세션마다 바꿀 수 있다.
    - 구독 규칙: Hermes의 모델 목록에는 Anthropic 모델도 있다. Claude 구독(OAuth) 자격 증명을 Hermes에서 쓰는 것은 앱의 구독 규칙(공식 `claude` CLI로만 사용)에 맞지 않으므로, 앱에서는 그런 모델을 고르지 않는다. 자격 증명 종류를 확인하는 방법(`hermes usage --json` 등)은 이 단계에서 정한다.
  - 사용량: 로컬 모델은 한도가 없다. 외부 제공자를 쓰면 `hermes usage --json`으로 한도를 읽는다. ACP의 `usage_update`는 문맥 창 사용량(예: 262,144 중 13,902)이지 요금제 한도가 아니다.
  - 속도: 로컬 4B 모델로 간단한 지시가 240초 안에 끝나지 않았다. 실행 시간 제한과 중지(`session/cancel`)를 둔다.
  - 메시지 통로(5-1): ACP의 `session/new`에 MCP 서버 목록을 넘길 수 있다. 1-5의 메시지 MCP 서버를 이 방식으로 붙인다(미검증).
  - `--accept-hooks`(확인 안 된 훅 자동 승인)는 쓰지 않는다.
  - 에이전트 종류에 `hermes`를 추가한다: `shared`의 `AgentKind`와 `agents.kind`의 CHECK 제약(스키마 버전 2).
  - 로그인 상태 확인: `hermes acp --check`와 ACP `initialize`의 `authMethods`.
- **Gemini CLI 어댑터:** 지금은 추가할 계획이 없다. 이 PC에 설치되어 있지 않아 검증도 하지 않았다. 다시 추진하면 1-1·1-2와 같은 항목(JSON 출력, 세션 이어 실행, 승인 요청, 사용량, 로그인 상태)을 먼저 확인하고, ACP를 지원하면 Hermes용으로 계획한 ACP 공통 어댑터로 붙인다.

---

## Phase 4 — 작업 현황과 실행 관리

**최신 진행 기록 (2026-11-27):** 사용자가 Phase 4 테스트를 마무리하고 main 병합을 승인했다. 작업 실행·승인·터미널 출력과 실제 이미지 첨부·내용 인식을 사용자 화면에서 확인했다. 최종 자동 검사는 Rust 84개·화면 상태 24개 및 fmt·clippy·화면 빌드를 통과했다. 아래 항목의 검토 대기 표시는 각 구현 시점의 기록이며, 이번 승인으로 Phase 4 병합을 진행한다. 작업 보드 조작 편의성과 Markdown 표시는 후속 개선으로 남긴다.

- **4-1.** 에이전트 카드를 만든다: 상태, 현재 작업, 진행 단계, 사용률(한도에 가장 가까운 창 기준).
  - 구현·검증 기록: `feature/phase4-1-agent-cards`, `docs/phase4-1-review.md`. 사용자 검토 대기이며 완료 판정·main 병합은 하지 않았다.
- **4-2.** 실행 제어를 만든다: 지시, 일시정지, 재개, 중지.
  - 구현·검증 기록: `feature/phase4-2-execution-controls`, `docs/phase4-2-review.md`. 4-1 변경을 포함하며 사용자 검토 대기다. 완료 판정·main 병합은 하지 않았다.
- **4-3.** 실시간 활동 로그를 만든다: 파일 변경, 셸 명령, 오류 필터.
  - 구현·검증 기록: `feature/phase4-3-activity-log`, `docs/phase4-3-review.md`. 4-1·4-2 변경을 포함하며 사용자 검토 대기다. 완료 판정·main 병합은 하지 않았다.
- **4-4.** 작업 보드를 만든다: 대기, 진행 중, 검토, 완료. 카드를 끌어서 담당 에이전트를 바꿀 수 있다.
  - 구현·검증 기록: `feature/phase4-4-task-board`, `docs/phase4-4-review.md`. 4-1~4-3 변경을 포함하며 사용자 검토 대기다. 작업 등록·배정·실행과 상태 연동을 검증했으며 완료 판정·main 병합은 하지 않았다.
- **4-5.** 승인 대기열을 만든다.
  - 사용자 테스트: 승인 기능이 정상 작동한다고 확인했다. main 병합 승인은 별도로 받지 않았다.
  - 구현·검증 기록: `feature/phase4-5-approval-queue`, `docs/phase4-5-review.md`. 전체·에이전트별 대기열과 승인·거부·현재 CLI 세션의 항상 허용을 구현했다. CLI가 제공한 범위만 노출하며 사용자 검토 대기다. 완료 판정·main 병합은 하지 않았다.
  - 승인 요청 출처: Claude Code는 실행 스트림의 `control_request`(대안: `PermissionRequest` 훅), Codex는 `app-server`의 `item/*/requestApproval`.
  - Codex는 승인과 샌드박스가 별개다. 승인해도 샌드박스가 막으면 실패하므로 두 설정을 함께 다룬다.
  - 앱에서 승인, 거부, 항상 허용을 처리한다.
- **4-6.** 터미널 화면(xterm.js + portable-pty)을 만든다. 필요할 때 에이전트 세션을 직접 들여다보는 용도다.
  - 사용자 협의로 xterm.js 출력 화면 + 하단 입력창·이미지 첨부·전송 방식으로 구현했다. 기존 구조화된 지시 통로를 사용하며 portable-pty를 통한 자유 키 입력·CLI 메뉴 제어는 이번 범위에서 제외했다.
  - 구현·검증 기록: `feature/phase4-6-agent-terminal`, `docs/phase4-6-review.md`. 4-1~4-5 변경을 포함하며 사용자 검토 대기다. 완료 판정·main 병합은 하지 않았다.

---

## Phase 5 — 에이전트 간 소통

**설계 조사 기록 (2026-11-30):** 공개 프로젝트(mcp_agent_mail, Patchcord, agmsg)와 Claude Code(Agent Teams, Channels)·Codex app-server 문서를 조사해 아래 방안을 더했다. 1-5의 결정(직접 만든 MCP 서버 + SQLite)은 그대로 유지한다. A2A, ACP, claude-squad, Claude Code 훅 문서는 아직 조사하지 않았다. 5-4의 메시지 형식과 5-6의 수치는 조사를 바탕으로 정한 제안이며, 구현하면서 조정한다.

- **5-1.** 메시지 통로를 구현한다(1-5에서 고른 방식).
  - 에이전트에게 주는 도구: `send_message`, `read_inbox`, `claim_task`
  - 에이전트마다 고정 이름을 두고, 메시지는 대화 묶음(스레드)과 답장 대상(`parent_msg_id`)으로 연결한다. (mcp_agent_mail 방식)
  - 받은 메시지 중 처리하지 않은 `request`가 있으면 새 `request`를 보내지 못하게 한다. 쌓이기만 하고 처리되지 않는 메시지를 줄이기 위해서다. (Patchcord 방식)
  - `send_message`에 `interrupt` 값을 둔다. 참이면 실행 중인 턴에 바로 넣고, 거짓이면 다음 턴까지 기다린다. (Codex 하위 에이전트 `send_input` 방식)
  - `claim_task`는 Claude Code Agent Teams와 같은 규칙을 따른다. 가져가기는 원자적으로 처리하고, 의존 작업이 끝나지 않은 작업은 가져갈 수 없다. 작업 잠금에는 만료 시간을 두고 데몬이 만료를 처리한다.
  - 파일 잠금은 강제가 아닌 권고용으로 둔다. 누가 어떤 파일을 고치는지 보여 주되 교착을 만들지 않기 위해서다. (mcp_agent_mail 방식)
  - Agent Teams 자체는 쓰지 않는다. 실험 기능이고 Claude 세션끼리만 통하기 때문이다.
- **5-2.** 모든 메시지를 데몬을 거쳐 SQLite에 저장한다.
  - 메시지마다 종류, `root_id`, `parent_msg_id`, `hop`(전달 횟수), `requires_ack`, `expires_at`, 전달 상태를 저장한다.
  - Codex 턴을 시작할 때 `root_id`·`parent_msg_id`를 `rootTurnId`·`parentTurnId`로 넘겨 Codex 기록에서도 원인 관계가 보이게 한다.
- **5-3.** 쉬고 있는 에이전트를 깨운다.
  - 메시지가 오면 해당 세션을 이어서 실행하면서 메시지를 새 지시로 넣는다.
  - Codex는 메시지가 오면 바로 반응하는 이벤트 방식이 없으므로, 데몬이 깨우는 역할을 맡는다.
  - 에이전트 상태에 따라 전달 방식을 나눈다.

    | 상태 | Codex (app-server) | Claude Code |
    |---|---|---|
    | 작업 중 | `turn/steer` (`expectedTurnId`로 엇갈림 방지) | Channels 알림으로 실행 중 세션에 넣기 (선택) |
    | 쉬는 중 | `thread/resume` 후 `turn/start` | `--resume`으로 이어 실행 |
    | 참고만 할 내용 | `thread/inject_items` (턴을 새로 열지 않음) | 다음 턴에 함께 전달 |

  - Claude Channels는 연구 미리보기 기능이다. 실행할 때 `--channels`를 켜야 하고, 새 MCP 버전과 연결하면 메시지가 전달되지 않는 문제가 보고되어 `MCP_PROTOCOL_NEGOTIATION=legacy`가 필요하다. 그래서 `--resume` 방식을 기본 경로로 두고, Channels는 검증한 뒤 추가한다.
  - app-server가 과부하 오류(-32001)를 주면 대기 시간을 늘려 가며 다시 시도한다.
- **5-4.** 작업 인계 형식을 정한다: 인계 노트, 관련 파일, 다음 단계.
  - 받는 에이전트는 보낸 쪽 대화 기록을 보지 못한다. 인계 노트만 읽고 일을 이어받을 수 있어야 한다.
  - 메시지 종류: `handoff`, `request`, `reply`, `ack`, `fyi`
  - 인계 본문(Markdown): 목표와 완료 기준 / 현재 상태(브랜치·커밋) / 수정한 파일과 잡고 있는 잠금 / 막힌 점 / 다음 단계 하나 / 검증 명령
  - 관련 파일은 내용을 붙여 넣지 않고 경로로 넘긴다.
- **5-5.** "에이전트 대화" 화면을 만든다.
  - 메시지 목록, 받는 대상 선택, 사용자 끼어들기
  - 대화 묶음별로 보여 주고, 전달 횟수와 남은 한도를 함께 표시한다.
- **5-6.** 무한 대화를 막는 장치를 둔다.
  - 한 작업당 최대 메시지 수, 최대 실행 시간
  - 사람의 확인이 필요한 지점을 둔다.
  - 이유: 구독 플랜은 일반적인 개인 사용을 전제로 한다. Anthropic은 Agent Teams가 단일 세션보다 토큰을 약 7배 쓴다고 안내한다(plan 모드 기준).
  - 규칙은 프롬프트로 부탁하지 않고 데몬이 직접 강제한다.
    - 같은 `root_id` 안에서 전달 횟수가 상한(초안 6~8)을 넘으면 사용자에게만 전달한다.
    - 만료된 메시지(`expires_at`)로는 깨우지 않는다.
    - `request`와 `handoff`만 에이전트를 깨운다. `ack`, `fyi`, 인사 메시지로는 깨우지 않는다.
    - 에이전트별로 깨우는 간격에 대기 시간을 두고, 몰려온 메시지는 한 번에 묶어 전달한다.
    - 두 에이전트가 작업 상태 변화 없이 정해진 횟수만큼 주고받으면 그 대화를 일시정지한다.
    - 같은 받는 사람·본문·`root_id`의 메시지가 짧은 시간 안에 반복되면 한 번만 전달한다.
    - 병합·삭제 같은 위험한 요청에는 사람의 확인을 요구하고, 전체 대화를 멈추는 스위치를 둔다.
  - 다른 에이전트가 보낸 내용은 신뢰할 수 없는 내용으로 표시해 넘긴다(Codex `AdditionalContextKind::Untrusted`, Claude `<channel source=...>` 태그). 에이전트끼리 프롬프트를 조작하는 것을 막기 위해서다.

---

## Phase 6 — 사용량과 한도

- **6-1.** 사용량 수집기를 만든다. 에이전트별 수집 방식은 1-3 결과를 따른다.
  - Codex: `app-server`의 `account/rateLimits/read`로 1분마다 조회한다. 실패하면 세션 기록 파일의 `rate_limits`를 읽는다.
  - Claude Code: 실행 없이 조회하는 방법이 없다. 실행할 때마다 스트림의 `rate_limit_event`로 갱신하고, 그 사이에는 마지막 값을 보여준다. `resetsAt`이 지나면 0으로 본다.
  - 한도 창 구성은 계정마다 다르다(예: Codex는 주간 창 하나뿐일 수 있음). 창 길이는 고정으로 두지 않고 받은 값으로 판단한다.
- **6-2.** 로컬 로그에서 하루 토큰 사용량을 집계한다.
- **6-3.** 사용량·한도 화면을 만든다.
  - 요약 타일, 에이전트별 한도 막대, 초기화 일정표
- **6-4.** 한도 정책을 만든다. 사용률은 에이전트의 한도 창 중 가장 높은 값을 기준으로 한다.
  - 80%에 닿으면 알림
  - 95%에 닿으면 현재 단계를 커밋하고 인계 노트를 남긴 뒤, 여유 있는 에이전트에게 인계
  - 한도가 초기화되면 멈춘 작업을 자동으로 재개
  - 주간 사용률 90% 이상이면 새 작업을 배정하지 않음
- **6-5.** 작업을 배정할 때 남은 한도를 배정 기준에 반영한다.

---

## Phase 7 — 알림

- **7-1.** 이벤트를 4종으로 분류한다: 승인 필요, 입력 대기, 작업 완료, 오류·한도.
- **7-2.** OS 알림을 띄운다.
  - tauri-plugin-notification으로 보낸다.
  - 알림 클릭 시 해당 에이전트 화면으로 이동한다(`onAction`).
  - 승인/거부 버튼은 action type으로 등록한다.
- **7-3.** 앱 안 알림을 만든다.
  - 토스트: 완료는 자동으로 닫히고, 승인·입력 대기는 사용자가 닫을 때까지 유지
  - 사이드바 배지, 에이전트 상태 점 주위의 링
- **7-4. (조건부) OS별 알림 클릭 처리를 직접 구현**
  - **1-4 검증에서 알림 클릭이나 버튼이 동작하지 않는 OS가 있으면 이 작업을 진행한다.**
  - Windows: 토스트 알림 클릭 처리를 직접 구현
  - macOS: 알림 센터 클릭 처리를 직접 구현
  - Linux: notify-rust의 알림 버튼 기능으로 구현
  - 대안 플러그인(tauri-plugin-notifications 등)도 비교해 본다.
  - 모든 OS에서 다 해결이 안 되면, 클릭 시 앱 창만 앞으로 가져오고 알림 센터에서 해당 항목을 강조하는 방식으로 대신한다.
- **7-5.** 알림 센터 화면을 만든다: 종류별 필터, 읽음 처리, 승인·답변 바로 하기.
- **7-6.** 알림 설정을 만든다.
  - 종류별로 OS 알림, 소리, 토스트를 켜고 끈다.
  - 소음 줄이기:
    - 보고 있는 에이전트는 OS 알림 생략
    - 연속된 완료 알림 묶기
    - 방해 금지 시간대

---

## Phase 8 — 안정화와 배포

- **8-1.** 오류 처리를 정리한다: CLI 종료, 인증 만료, 네트워크 오류, 데몬 재시작.
- **8-2.** CLI 업데이트에 대응한다.
  - 출력 형식이 바뀌면 경고를 띄운다.
  - 어댑터별 버전 호환 표를 관리한다.
- **8-3.** 설정과 데이터를 백업하고 복원할 수 있게 한다.
- **8-4.** 빌드와 코드 서명을 준비한다(macOS 공증, Windows 서명).
- **8-5.** 자동 업데이트를 넣는다.
- **8-6.** 사용 문서를 쓴다: 설치, 에이전트 연결, 정책 주의 사항.

---

## 위험 요소


| 위험                        | 영향                | 대응                                   |
| ------------------------- | ----------------- | ------------------------------------ |
| Anthropic·OpenAI 정책 변경    | 구독 연결 방식이 막힐 수 있음 | API 키 전환 옵션 유지 (개요 참고)               |
| Codex 사용량 API가 비공식        | 업데이트 때 깨질 수 있음    | 실패하면 세션 기록 파일의 `rate_limits`로 대체, 그것도 실패하면 "확인 불가"로 표시 |
| Codex에 이벤트 방식 메시지 수신이 없음  | 실시간 대화가 늦어짐       | 데몬이 세션을 이어서 실행하며 깨움 (5-3)            |
| Tauri 알림 클릭이 OS마다 다를 수 있음 | 알림을 눌러도 이동하지 않음   | Windows는 1-4에서 확인됨. 다른 OS는 지원할 때 확인 후 7-4 진행 |
| 에이전트 실행마다 토큰 비용이 큼       | 깨우기(5-3)를 자주 하면 한도가 빨리 소진됨 | Claude는 기본 도구 6개로 제한(약 79% 감소), 도구는 고급 설정에서 추가 |
| 비공식 인터페이스에 의존            | CLI 업데이트 때 승인·사용량 기능이 깨질 수 있음 | Claude `--permission-prompt-tool stdio`는 `PermissionRequest` 훅, Codex `app-server`는 `exec --json`을 대안으로 유지 (8-2) |
| 기존 사용자 설정과 충돌             | 다른 도구(Codex 데스크톱 앱, Orca 등)가 깨질 수 있음 | 사용자 설정 파일은 고치지 않고 실행 인자로만 설정을 넘김 |
| Hermes 셸 명령이 승인 없이 실행됨 (보류 중) | 편집을 거부해도 셸 명령으로 같은 일을 할 수 있음 | 연동을 다시 시작할 때 ACP 모드 터미널 도구를 끄거나 승인받게 하는 설정을 찾고, 없으면 화면에 표시 |
| 작업 저장소에 든 설정·훅이 실행됨      | 남이 만든 저장소에서 작업하면 그 저장소의 Claude 훅이 실행될 수 있음 | 작업 폴더를 정할 때 `.claude/` 설정이 있으면 화면에 알림 (3-3) |
| Linux WebKitGTK 렌더링 차이    | 화면 깨짐             | 주로 쓰는 OS부터 지원, Linux는 나중에            |
| 공식 앱의 기능 추가               | 일부 기능이 겹침         | 차별점(한도 기반 배분)에 집중                    |
| 에이전트끼리 대화가 멈추지 않음         | 한도가 금방 소진됨        | 5-6 제한 장치                            |


---

## 참고 자료

- Tauri notification v2.6.0 릴리스 노트: [https://v2.tauri.app/release/notification/v2.6.0/](https://v2.tauri.app/release/notification/v2.6.0/)
- Claude Code 법률·컴플라이언스(인증 정책): [https://code.claude.com/docs/en/legal-and-compliance](https://code.claude.com/docs/en/legal-and-compliance)
- Claude Code Agent Teams: [https://code.claude.com/docs/en/agent-teams](https://code.claude.com/docs/en/agent-teams)
- Codex hooks: [https://developers.openai.com/codex/hooks](https://developers.openai.com/codex/hooks)
- Paseo — Tauri에서 Electron으로 옮긴 이유: [https://paseo.sh/blog/i-was-wrong-about-electron](https://paseo.sh/blog/i-was-wrong-about-electron)
- agmsg: [https://github.com/orangewk/agmsg](https://github.com/orangewk/agmsg)
- Patchcord: [https://github.com/ppravdin/patchcord](https://github.com/ppravdin/patchcord)
- mcp_agent_mail (Rust 판): [https://github.com/Dicklesworthstone/mcp_agent_mail_rust](https://github.com/Dicklesworthstone/mcp_agent_mail_rust)
- Codex App Server (`turn/steer`, `thread/inject_items`): [https://developers.openai.com/codex/app-server](https://developers.openai.com/codex/app-server)
- CodexBar (사용량 수집 방식 참고): [https://github.com/steipete/CodexBar](https://github.com/steipete/CodexBar)
