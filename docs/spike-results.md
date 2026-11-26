# Phase 1 기술 검증 결과

> 검증일: 2026-11-26 · 환경: Windows 11 Pro (10.0.26300), rustc 1.99.1
> 대상 버전: Claude Code 2.1.312 · Codex CLI 0.163.0 · Ollama 0.40.18 · Gemini CLI 미설치
> 스파이크 코드: `spikes/` (실행 결과물은 `D:\Monochrome\spike-scratch\`에 있고 저장소에는 넣지 않음)

## 요약

| 항목 | 결과 | 결정 |
| --- | --- | --- |
| 1-1 Claude Code 실행·출력 | 동작 확인 | `claude -p` + stream-json을 데몬에서 실행 |
| 1-2 Codex 실행·출력 | 동작 확인 (승인은 `exec`에서 불가) | 기본은 `codex app-server`, 단순 실행은 `codex exec --json` |
| 1-3 사용량 읽기 | 둘 다 읽힘 | Claude는 스트림의 `rate_limit_event`, Codex는 `account/rateLimits/read` |
| 1-4 Tauri 알림 클릭 | Windows에서 버튼 동작 확인, 일부 미검증 | 플러그인 그대로 사용, 7-4는 보류 (아래 미검증 항목 참고) |
| 1-5 메시지 방식 | 직접 만든 MCP 서버로 왕복 성공 | 후보 3 (직접 만든 MCP 서버) 채택 |
| 1-6 훅 수신 | 둘 다 로컬 HTTP로 도착 | Claude는 `type: "http"` 훅, Codex는 `Stop` 훅만 사용 (`notify`는 쓰지 않음) |

막힌 항목은 없다. 다만 확인하지 못한 부분이 있어 맨 아래 "미검증 항목"에 모았다.

---

## 1-1. Claude Code 실행과 출력 읽기

**결과: 동작한다.** Rust(tokio)에서 실행해 이벤트를 읽고 세션을 이어 실행하는 것까지 확인했다 (`spikes/cli-stream`).

실행 명령:

```
claude -p "<프롬프트>" --output-format stream-json --verbose [--resume <session_id>]
```

- 출력은 한 줄에 JSON 하나다. 관찰한 이벤트 `type`:
  - `system` (`subtype`: `init`, `hook_started`, `hook_response`, `session_state_changed`)
  - `assistant` (본문 `message.content[]`에 `text` 또는 `tool_use`)
  - `user` (`tool_result`가 여기에 담겨 온다)
  - `rate_limit_event` (사용량, 1-3 참고)
  - `result` (종료. `result`, `is_error`, `permission_denials`, `total_cost_usd`, `usage`, `num_turns`)
- 세션 id는 모든 이벤트의 `session_id`에 있다.
- `--resume <session_id>`로 이어 실행하면 같은 `session_id`가 유지되고 이전 대화를 기억한다.
- `--output-format stream-json`은 `--verbose`가 함께 있어야 한다.

**승인 요청 처리**도 확인했다 (`spikes/claude/claude_host.py`).

```
claude -p --input-format stream-json --output-format stream-json --verbose \
       --permission-mode manual --permission-prompt-tool stdio
```

- 승인이 필요한 도구가 나오면 stdout으로 `{"type":"control_request","request":{"subtype":"can_use_tool","tool_name":...,"input":...}}`이 온다.
- stdin으로 `control_response`를 보내 승인(`behavior: "allow"`) 또는 거부(`behavior: "deny"`)한다.
- 거부하면 파일이 만들어지지 않았고 `result.permission_denials`에 기록됐다. 승인하면 파일이 만들어졌다.
- `--permission-prompt-tool stdio`를 빼면 요청이 오지 않고 자동으로 거부된다.

**구현할 때 주의할 점**

- stdin을 닫거나 연결해 두지 않으면 3초간 입력을 기다린 뒤 경고를 낸다. `Stdio::null()`로 닫는다.
- 사용자의 전역 설정(`~/.claude`)이 그대로 적용된다. 이 PC에서는 `echo` 명령이 승인 없이 실행됐다. 앱이 권한을 직접 관리하려면 `--setting-sources`로 읽을 설정 범위를 정해야 한다.
- 전역 플러그인·MCP 때문에 짧은 실행 한 번에도 캐시 생성 토큰이 약 4만 4천 개 들었다. 검증 약 10회로 5시간 사용률이 1%에서 5%로 올랐다. 데몬이 실행할 때는 `--strict-mcp-config` 등으로 불필요한 로딩을 줄일 필요가 있다.
- `--permission-prompt-tool stdio`는 도움말에 값 설명이 없는 방식이다. 버전이 바뀌면 깨질 수 있으므로, 대안으로 `PreToolUse`/`PermissionRequest` 훅(1-6)을 함께 준비한다.

## 1-2. Codex CLI 실행과 출력 읽기

**결과: 동작한다.** 비대화형 실행과 JSON 출력이 있고, 세션 이어 실행도 된다. 단, 승인 요청은 `exec`에서는 나오지 않고 `app-server`에서만 나온다.

### `codex exec --json` (단순 실행)

```
codex exec --json --skip-git-repo-check [-s read-only] "<프롬프트>"
codex exec resume <thread_id> --json --skip-git-repo-check "<프롬프트>"
```

- 관찰한 이벤트 `type`: `thread.started`(`thread_id`), `turn.started`, `item.started`, `item.completed`, `turn.completed`(`usage`)
- `item.type`: `agent_message`, `command_execution`(`command`, `aggregated_output`, `exit_code`, `status`), `mcp_tool_call`, `error`
- `exec resume <thread_id>`로 이어 실행하면 같은 `thread_id`가 유지되고 이전 대화를 기억한다. Rust에서도 확인했다.
- **승인 요청 이벤트는 없다.** `exec`는 승인 정책이 `never`로 고정이라, 막힌 동작은 묻지 않고 실패한다 (`read-only` 샌드박스에서 파일 쓰기가 "액세스 거부"로 실패).

### `codex app-server` (승인이 필요한 실행)

stdio로 JSON-RPC를 주고받는다 (`spikes/codex/codex_appserver.py`). 실험적(experimental) 기능으로 표시돼 있다.

- 흐름: `initialize` → `initialized` 알림 → `thread/start` → `turn/start` → `turn/completed` 알림
- 승인이 필요하면 서버가 `item/commandExecution/requestApproval` 요청을 보낸다. `{"decision":"decline"}` 또는 `{"decision":"accept"}`로 답한다. 거부·승인 모두 응답이 반영되는 것을 확인했다.
- 승인과 샌드박스는 별개다. `read-only` 샌드박스에서는 승인해도 쓰기가 실패했다. 쓰기를 허용하려면 샌드박스를 `workspace-write`로 올려야 한다.
- 프로토콜 정의는 `codex app-server generate-json-schema --out <폴더>`로 뽑을 수 있다 (요청 105종, 서버 요청 10종, 알림 85종).

**구현할 때 주의할 점**

- stdin을 닫지 않으면 `Reading additional input from stdin...` 상태로 기다린다.
- Windows에서 명령 출력(`aggregated_output`)의 한글이 깨져서 온다 (PowerShell의 CP949 출력이 UTF-8로 잘못 해석됨). 표시하기 전에 처리 방법을 정해야 한다.
- PATH에 `codex.exe`(공식 설치본)와 `codex.cmd`(npm)가 함께 있다. Rust의 `Command::new("codex")`는 `.exe`를 찾아 실행했다. `.cmd`만 있는 환경은 따로 확인이 필요하다.

## 1-3. 사용량 읽기

**결과: 둘 다 읽을 수 있다.**

### Claude Code

스트림(1-1)에 `rate_limit_event`가 매 실행마다 한 번 온다.

```json
{"status":"allowed","rateLimitType":"five_hour","resetsAt":1795669800,
 "unifiedWindows":{
   "five_hour":{"utilization":0.01,"resetsAt":1795669800,"status":"allowed"},
   "seven_day":{"utilization":0.01,"resetsAt":1795881600,"status":"allowed"}}}
```

- `utilization`은 0~1 사이 비율이고 `resetsAt`은 초 단위 epoch이다. 5시간·주간 값이 모두 있다.
- **한계:** 실행을 한 번 해야만 값이 온다. 실행 없이 조회하는 방법은 확인하지 못했다. 1분마다 갱신(6-1)하려면 실행이 없는 동안에는 마지막 값을 보여주고, `resetsAt`이 지나면 0으로 본다.
- PLAN에 적힌 statusLine의 `rate_limits`와 `/usage` 출력은 대화형 화면 전용이라 이번에 확인하지 않았다.

### Codex

두 가지 경로를 확인했다.

1. `codex app-server`의 `account/rateLimits/read` — 실행 없이 조회된다. **이 방법을 쓴다.**

   ```json
   {"rateLimits":{"limitId":"codex","planType":"prolite",
     "primary":{"usedPercent":0,"windowDurationMins":10080,"resetsAt":1796198445},
     "secondary":null,"rateLimitReachedType":null}}
   ```

   변경 알림 `account/rateLimits/updated`도 프로토콜에 있다 (수신은 확인하지 않음).
2. 세션 기록 파일 `~/.codex/sessions/<연>/<월>/<일>/rollout-*.jsonl`의 `token_count` 이벤트 안 `rate_limits` — 같은 값이 들어 있다. 1번이 실패할 때 대안으로 쓴다.

- 이 계정에서는 `primary`가 주간(10080분) 창 하나뿐이고 `secondary`는 `null`이었다. 요금제에 따라 창 구성이 다를 수 있으므로 "5시간/주간"을 고정으로 가정하지 말고 `windowDurationMins`로 판단한다.
- 둘 다 공식 문서로 보장된 API가 아니다 (app-server는 experimental). 실패하면 "확인 불가"로 표시한다.

## 1-4. Tauri 알림 클릭 처리

**결과: Windows에서 알림 버튼(승인/거부)이 `on_action`으로 전달된다.** 본문 클릭과 다른 OS는 아직 확인하지 못했다.

검증 앱: `spikes/tauri-notify` (tauri 2.12.7, tauri-plugin-notification 2.8.1). Rust에서 동작 종류(`approval`: 승인/거부)를 등록하고 `Notification::on_action`으로 받는다.

| OS | 알림 표시 | 본문 클릭 (`tap`) | 버튼 (승인/거부) | 비고 |
| --- | --- | --- | --- | --- |
| Windows 11 | 확인 | **미확인** (아직 눌러 보지 않음) | **확인** (승인 2회, 거부 1회를 사용자가 직접 눌렀고 누른 그대로 `approve` 2회, `deny` 1회가 기록됨) | 개발 빌드(`target\debug`)에서 실행 |
| macOS | 미검증 | 미검증 | 미검증 | 장비 없음 |
| Linux | 미검증 | 미검증 | 미검증 | 장비 없음 |

플러그인 소스(`desktop.rs`)와 릴리스 노트에서 확인한 내용 (실행해 본 것은 아님):

- 2.6.0부터 데스크톱에서 클릭(`tap`)과 버튼 동작을 `onAction`과 Rust `Notification::on_action`으로 알려준다. 공식 문서 페이지는 아직 "Actions는 모바일 전용"이라고 적혀 있어 최신 상태가 아니다.
- Windows·macOS: 알림이 화면에 떠 있는 동안만 클릭이 전달된다. 알림 센터로 넘어간 뒤의 클릭은 전달되지 않는다.
- macOS: 버튼이 2개 이상이면 "옵션" 메뉴 안에 표시된다.
- Linux: 알림 서버가 `ActionInvoked`를 보내 줄 때만 동작한다.
- Windows: 개발 빌드에서는 앱 id가 설정되지 않아 보낸 앱이 PowerShell로 표시된다. 설치된 앱에서만 앱 이름·아이콘이 제대로 나온다.
- 처리기를 등록하기 전에 보낸 알림은 동작이 전달되지 않는다. 앱 시작 시 처리기를 먼저 등록해야 한다.

**결정:** 플러그인을 그대로 쓴다. 7-4(OS별 직접 구현)는 지금 시작하지 않는다. 알림 센터로 넘어간 알림은 클릭이 오지 않으므로, 앱 안 알림 센터(7-5)에서 승인·거부를 처리할 수 있게 하는 것을 기본 경로로 삼는다.

## 1-5. 에이전트 간 메시지 방식

**결정: 후보 3, 직접 만든 MCP 서버.**

실제 왕복을 확인했다 (`spikes/msg-bus/bus_server.py`, 도구 `send_message`·`read_inbox`, 저장은 SQLite).

1. Claude가 `send_message`로 Codex에게 질문을 보냄
2. Codex가 `read_inbox`로 읽고 `send_message`로 답을 보냄 ("17 times 3 is 51.")
3. Claude가 같은 세션을 `--resume`으로 이어 실행해 `read_inbox`로 답을 읽음

연결 방법:

- Claude: `--mcp-config <파일> --strict-mcp-config --allowedTools "mcp__bus__send_message,mcp__bus__read_inbox"`
- Codex: `-c mcp_servers.bus.command=...`, `-c mcp_servers.bus.args=[...]`, `-c mcp_servers.bus.default_tools_approval_mode="approve"`
  - 마지막 설정이 없으면 `exec`에서 `MCP tool call requires approval, but approval policy is never`로 실패한다.

후보 비교 (후보 1·2는 저장소 README만 읽었고 설치·실행은 하지 않았다):

| | agmsg | Patchcord | 직접 만든 MCP 서버 |
| --- | --- | --- | --- |
| 방식 | bash + sqlite3 스크립트, 스킬/훅으로 연결 | MCP 서버 + 공유 메시지 버스 | 데몬이 띄우는 MCP 서버 + SQLite |
| 데이터 위치 | 로컬 | 기본은 patchcord.dev(외부 전송). 자체 호스팅은 Supabase + Docker | 로컬 |
| Windows | Git Bash 필요 (PowerShell 미지원) | README상 지원 | 확인됨 |
| 라이선스 | MIT (README 기준) | MIT | 해당 없음 |
| 성숙도 | 별 0개, 릴리스 없음 | 별 4개, 릴리스 없음 | 해당 없음 |

직접 만드는 이유:

- 모든 메시지를 데몬을 거쳐 SQLite에 저장한다는 요구(5-2)와 구조가 같다. 데몬이 이미 저장소를 갖고 있다.
- 메시지 수 제한·사람 확인 지점(5-6), `claim_task`(5-1)를 데몬에서 직접 강제할 수 있다. agmsg는 작업 잠금이 없고 무한 대화 방지를 프롬프트에만 맡긴다.
- Patchcord는 기본 설정에서 메시지가 외부 서버로 나간다. 개인용 로컬 앱에 맞지 않는다.
- agmsg는 Windows에서 Git Bash에 의존한다.

**쉬는 에이전트 깨우기(5-3):** 두 CLI 모두 메시지가 왔다고 스스로 반응하지 않는다. 이번 검증처럼 데몬이 세션을 이어 실행(`--resume` / `exec resume`)하면서 "받은 편지함을 읽어라"를 지시하는 방식으로 한다.

## 1-6. 훅 수신

**결과: 두 CLI 모두 훅 이벤트가 로컬 HTTP(127.0.0.1)로 도착한다.**

### Claude Code

`--settings <파일>`에 훅을 넣어 실행했다. 훅 종류 `"type": "http"`를 쓰면 중간 스크립트 없이 바로 POST가 온다.

```json
{"hooks":{"Stop":[{"hooks":[{"type":"http","url":"http://127.0.0.1:47821/claude/Stop"}]}]}}
```

| 훅 | 수신 | 주요 필드 |
| --- | --- | --- |
| `PreToolUse` | 확인 | `session_id`, `tool_name`, `tool_input`, `tool_use_id`, `permission_mode`, `cwd` |
| `Stop` | 확인 | `session_id`, `last_assistant_message`, `stop_hook_active`, `transcript_path` |
| `Notification` | 미확인 | 비대화형 실행에서는 발생하지 않았다 |
| `PermissionRequest` | 미확인 | 승인 요청이 생기지 않는 실행이었다 |

### Codex

훅은 명령 실행 방식(`type: "command"`)만 확인했으므로, 받은 내용을 HTTP로 넘기는 작은 전달 프로그램이 필요하다 (`spikes/hooks/hook_forward.py`). 훅은 stdin으로, `notify`는 마지막 인자로 JSON을 넘긴다.

| 경로 | 수신 | 주요 필드 |
| --- | --- | --- |
| `hooks`의 `PreToolUse` | 확인 | `session_id`, `turn_id`, `tool_name`, `tool_input`, `tool_use_id` |
| `hooks`의 `Stop` | 확인 | `session_id`, `turn_id`, `last_assistant_message`, `stop_hook_active` |
| `notify` | 확인 | `type: "agent-turn-complete"`, `thread-id`, `turn-id`, `last-assistant-message` |

- **중복 발동을 실제로 관찰했다.** 같은 턴에 `Stop` 훅(먼저)과 `notify`(0.2초 뒤)가 모두 왔다.
- **결정: `Stop` 훅만 쓴다.** `notify`는 값이 하나뿐인 설정인데, 이 PC에서는 이미 Codex 데스크톱 앱이 쓰고 있다. 앱이 덮어쓰면 기존 기능이 깨진다.
- 사용자의 `~/.codex/hooks.json`도 이미 다른 도구(Orca)가 쓰고 있다. 사용자 설정 파일을 고치지 않고, 실행할 때 `-c hooks.Stop=[...]`로 넘기는 방식이 동작했다.
- 스크래치 폴더의 프로젝트 `.codex/hooks.json`은 실행되지 않았다 (신뢰되지 않은 프로젝트로 보인다).
- 이번 검증은 `--dangerously-bypass-hook-trust`를 붙여 실행했다. 이 옵션 없이 `-c`로 넘긴 훅이 실행되는지는 확인하지 않았다.

---

## 계획에 반영할 점

1. **Codex 어댑터(3-4)는 `app-server`를 기본으로 한다.** 승인 요청과 사용량 조회가 모두 여기에만 있다. experimental이므로 `exec --json`을 대안으로 유지한다.
2. **승인 대기열(4-5)의 출처가 정해졌다.** Claude는 `control_request`(또는 `PermissionRequest` 훅), Codex는 `item/*/requestApproval`.
3. **사용량 창은 고정이 아니다.** Codex 계정에 따라 주간 창만 있을 수 있다. 한도 정책(6-4)의 "5시간 95%" 규칙은 "가장 먼저 닿는 창" 기준으로 일반화해야 한다.
4. **Claude 사용량은 실행이 있어야 갱신된다.** 6-1의 "1분마다 갱신"은 Claude에 대해 그대로는 불가능하다.
5. **기존 사용자 설정과 충돌하지 않게 한다.** 훅·MCP·알림 설정은 사용자 파일을 고치지 않고 실행 인자로 넘긴다.
6. **알림 센터로 넘어간 알림은 클릭이 오지 않는다.** 앱 안 알림 센터(7-5)가 승인·거부의 기본 경로다.

## 미검증 항목

| 항목 | 내용 | 확인 방법 |
| --- | --- | --- |
| 1-3 | Claude statusLine `rate_limits`, `/usage` 출력 | 대화형 세션에서 확인 |
| 1-3 | Claude 사용량을 실행 없이 조회하는 방법 | 미정 |
| 1-4 | Windows 알림 본문 클릭(`tap`) | 검증 앱에서 알림 본문을 클릭 |
| 1-4 | Windows 설치본(번들)에서의 앱 이름·아이콘, 알림 센터 클릭 | 번들 빌드 후 확인 |
| 1-4 | macOS, Linux 전체 | 해당 OS 장비 필요 |
| 1-5 | agmsg, Patchcord 실제 설치·실행 | 채택하지 않으므로 생략 |
| 1-6 | Claude `Notification`·`PermissionRequest` 훅, Codex `PermissionRequest` 훅 | 승인 요청이 생기는 대화형 실행에서 확인 |
| 1-6 | `--dangerously-bypass-hook-trust` 없이 `-c` 훅이 실행되는지 | 옵션을 빼고 재실행 |
| 공통 | Gemini CLI | 미설치. Phase 3-5 전에 설치 후 확인 |
