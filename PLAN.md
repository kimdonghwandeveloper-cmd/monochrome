# Monochrome — 개발 계획 (PLAN.md)

> 작성일: 2026-11-25 대상: 개인용 에이전트 오케스트레이션 데스크톱 앱 (Claude Code, Codex, Gemini CLI, Ollama 등)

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

- **3-1. 에이전트 어댑터 인터페이스**
  - 공통 동작: 실행, 중지, 메시지 보내기, 이벤트 스트림, 사용량 조회, 세션 재개
  - 사용자 설정 파일(`~/.claude`, `~/.codex`)은 고치지 않는다. 훅·MCP 등 필요한 설정은 실행 인자로 넘긴다.
  - 에이전트별 고급 설정에서 사용 도구를 추가할 수 있게 한다.
- **3-2. CLI 자동 감지**
  - PATH에서 설치된 CLI를 찾고, 로그인 상태를 확인한다.
- **3-3. Claude Code 어댑터**
  - `claude -p --input-format stream-json --output-format stream-json --verbose`로 실행하고, `--resume`으로 이어서 실행한다.
  - 사용자 설정을 읽지 않는다: `--setting-sources project --strict-mcp-config --mcp-config <앱 전용 파일>`
  - 기본 도구는 `Bash, Read, Edit, Write, Glob, Grep` 6개(`--tools`). 토큰 비용 때문이다(1-1 추가 검증: 약 79% 감소).
  - 승인 요청은 `--permission-prompt-tool stdio`의 `control_request`로 받는다. 이 방식이 깨질 때를 대비해 `PermissionRequest` 훅을 대안으로 둔다.
- **3-4. Codex 어댑터**
  - `codex app-server`(stdio JSON-RPC)를 기본으로 한다. 승인 요청과 사용량 조회가 여기에만 있다.
  - `app-server`는 experimental이므로 `codex exec --json`을 대안으로 유지한다(승인 요청 없음).
  - Codex 훅과 `notify`는 쓰지 않는다. 완료·도구 실행·승인 이벤트는 `app-server`에서 받는다.
  - 사용자 설정은 그대로 둔다. 앱이 실행한 세션에서 사용자의 기존 훅(Orca 등)이 함께 도는 것은 허용한다.
- **3-5. Gemini CLI 어댑터**
- **3-6. Ollama 어댑터** (로컬 HTTP API 사용)
- **3-7. 사용자 정의 에이전트**
  - 실행 명령 템플릿(`{prompt}` 자리 치환)으로 등록한다.
  - 고급 설정: 역할, 권한, 사용 도구, 작업 디렉터리, 사용량 출처
- **3-8. 화면**
  - 연동 화면: 연결된 에이전트만 표시
  - 에이전트 추가 화면: 고르기 → 자동 확인 → 버튼 하나로 연결
- **3-9. 에이전트 아이콘**
  - 아이콘 지정(이미지 업로드)과 기본 이니셜 표시를 지원한다.

---

## Phase 4 — 작업 현황과 실행 관리

- **4-1.** 에이전트 카드를 만든다: 상태, 현재 작업, 진행 단계, 사용률(한도에 가장 가까운 창 기준).
- **4-2.** 실행 제어를 만든다: 지시, 일시정지, 재개, 중지.
- **4-3.** 실시간 활동 로그를 만든다: 파일 변경, 셸 명령, 오류 필터.
- **4-4.** 작업 보드를 만든다: 대기, 진행 중, 검토, 완료. 카드를 끌어서 담당 에이전트를 바꿀 수 있다.
- **4-5.** 승인 대기열을 만든다.
  - 승인 요청 출처: Claude Code는 실행 스트림의 `control_request`(대안: `PermissionRequest` 훅), Codex는 `app-server`의 `item/*/requestApproval`.
  - Codex는 승인과 샌드박스가 별개다. 승인해도 샌드박스가 막으면 실패하므로 두 설정을 함께 다룬다.
  - 앱에서 승인, 거부, 항상 허용을 처리한다.
- **4-6.** 터미널 화면(xterm.js + portable-pty)을 만든다. 필요할 때 에이전트 세션을 직접 들여다보는 용도다.

---

## Phase 5 — 에이전트 간 소통

- **5-1.** 메시지 통로를 구현한다(1-5에서 고른 방식).
  - 에이전트에게 주는 도구: `send_message`, `read_inbox`, `claim_task`
- **5-2.** 모든 메시지를 데몬을 거쳐 SQLite에 저장한다.
- **5-3.** 쉬고 있는 에이전트를 깨운다.
  - 메시지가 오면 해당 세션을 이어서 실행하면서 메시지를 새 지시로 넣는다.
  - Codex는 메시지가 오면 바로 반응하는 이벤트 방식이 없으므로, 데몬이 깨우는 역할을 맡는다.
- **5-4.** 작업 인계 형식을 정한다: 인계 노트, 관련 파일, 다음 단계.
- **5-5.** "에이전트 대화" 화면을 만든다.
  - 메시지 목록, 받는 대상 선택, 사용자 끼어들기
- **5-6.** 무한 대화를 막는 장치를 둔다.
  - 한 작업당 최대 메시지 수, 최대 실행 시간
  - 사람의 확인이 필요한 지점을 둔다.
  - 이유: 구독 플랜은 일반적인 개인 사용을 전제로 한다.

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
- CodexBar (사용량 수집 방식 참고): [https://github.com/steipete/CodexBar](https://github.com/steipete/CodexBar)