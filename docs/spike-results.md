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
| 1-4 Tauri 알림 클릭 | Windows에서 본문 클릭·버튼 모두 확인 | 플러그인 그대로 사용, 7-4는 보류 |
| 1-5 메시지 방식 | 직접 만든 MCP 서버로 왕복 성공 | 후보 3 (직접 만든 MCP 서버) 채택 |
| 1-6 훅 수신 | 둘 다 로컬 HTTP로 도착 | Claude는 `type: "http"` 훅 사용. Codex는 훅을 쓰지 않고 `app-server` 이벤트로 대신함 |
| 추가: 토큰 비용·설정 충돌 | 도구 제한으로 입력 토큰 약 79% 감소 | Claude는 사용자 설정을 읽지 않고 기본 도구 6개로 실행. 도구는 고급 설정에서 추가 |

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
- 짧은 실행 한 번에도 입력 토큰이 약 4만 2천~4만 4천 개 들었다. 검증 약 10회로 5시간 사용률이 1%에서 5%로 올랐다. 원인과 해결은 아래 "추가 검증: 토큰 비용과 설정 충돌"에 정리했다.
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

**결과: Windows에서 알림 본문 클릭(`tap`)과 버튼(승인/거부)이 모두 `on_action`으로 전달된다.** 다른 OS는 아직 확인하지 못했다.

검증 앱: `spikes/tauri-notify` (tauri 2.12.7, tauri-plugin-notification 2.8.1). Rust에서 동작 종류(`approval`: 승인/거부)를 등록하고 `Notification::on_action`으로 받는다.

| OS | 알림 표시 | 본문 클릭 (`tap`) | 버튼 (승인/거부) | 비고 |
| --- | --- | --- | --- | --- |
| Windows 11 | 확인 | **확인** (사용자가 본문을 클릭했고 `tap`이 기록됨) | **확인** (승인 2회, 거부 1회를 사용자가 직접 눌렀고 누른 그대로 `approve` 2회, `deny` 1회가 기록됨) | 개발 빌드(`target\debug`)에서 실행 |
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
- `notify`는 값이 하나뿐인 설정인데, 이 PC에서는 이미 Codex 데스크톱 앱이 쓰고 있다. 앱이 덮어쓰면 기존 기능이 깨진다.
- 사용자의 `~/.codex/hooks.json`도 이미 다른 도구(Orca)가 쓰고 있다. 사용자 설정 파일을 고치지 않고, 실행할 때 `-c hooks.Stop=[...]`로 넘기는 방식은 동작했다.
- 스크래치 폴더의 프로젝트 `.codex/hooks.json`은 실행되지 않았다 (신뢰되지 않은 프로젝트로 보인다).

**훅 신뢰 문제 (추가 검증):**

- Codex는 훅마다 "출처:이벤트:순번"을 키로 내용의 해시(`trusted_hash`)를 `~/.codex/config.toml`의 `hooks.state`에 저장하고, 승인된 훅만 실행한다.
- 위의 수신 결과는 `--dangerously-bypass-hook-trust`를 붙여 실행한 것이다. **이 옵션을 빼면 `-c`로 넘긴 훅은 오류 없이 실행되지 않았다** (응답은 정상, 훅 수신 0건).
- 이 옵션은 해당 실행에서 켜진 모든 훅의 신뢰 확인을 끈다. 다른 도구나 플러그인의 훅이 바뀌어도 검사 없이 실행되므로 늘 붙여 쓰기에는 위험하다.

**결정: Codex에서는 훅을 쓰지 않는다.** 훅으로 받으려던 이벤트는 `app-server`(1-2)에서 모두 받을 수 있다.

| 훅으로 받으려던 것 | `app-server`에서 받는 방법 | 검증 |
| --- | --- | --- |
| 작업 완료 (`Stop`) | `turn/completed` 알림 | 확인 |
| 도구 실행 (`PreToolUse`) | `item/started` 알림 | 확인 |
| 승인 요청 (`PermissionRequest`) | `item/commandExecution/requestApproval` 요청 | 확인 (승인·거부) |

훅이 꼭 필요해지면, 데몬의 훅 명령을 고정된 경로 하나로 정하고 사용자가 Codex에서 한 번 승인하는 방식을 먼저 검토한다 (미검증). `--dangerously-bypass-hook-trust`는 쓰지 않는다.

## 추가 검증: 토큰 비용과 설정 충돌

### 토큰 비용

같은 짧은 프롬프트("PONG")를 옵션만 바꿔 실행해 입력 토큰을 쟀다 (모델 haiku).

| 실행 방식 | 입력 토큰 합계 | 비용 (USD) |
| --- | --- | --- |
| A. 기본 실행 | 41,665 | 0.0039 |
| B. A + MCP 끔 (`--strict-mcp-config`) | 41,924 | 0.0030 |
| C. B + 사용자 설정·스킬 끔 (`--setting-sources project --disable-slash-commands`) | 44,191 | 0.0090 |
| **D. C + 도구 6개로 제한** (`--tools "Bash,Read,Edit,Write,Glob,Grep"`) | **8,817** | **0.0008** |

- 토큰의 대부분은 플러그인·MCP가 아니라 Claude Code에 내장된 도구 설명이다 (이 PC 기본 약 30개). 도구를 제한하면 약 79% 줄어든다.
- C는 이 설정으로 처음 실행해 캐시를 새로 만드느라 비용이 더 나왔다.
- `--bare`(최소 모드)는 구독(OAuth) 로그인을 읽지 않고 API 키만 써서 이 프로젝트에는 쓸 수 없다.
- 한계: 아주 짧은 프롬프트로 잰 값이다. 실제 작업에서는 대화가 길어질수록 늘어난다. 캐시에서 읽은 토큰이 구독 한도에 어떻게 계산되는지는 확인하지 못했다.

### 설정 충돌

| 설정 | 현재 쓰는 도구 | 앱이 파일을 고치면 |
| --- | --- | --- |
| Codex `notify` (값 하나) | Codex 데스크톱 앱 | 데스크톱 앱 기능이 깨진다 |
| Codex `hooks.json` | Orca | Orca가 깨질 수 있다 |
| Claude 전역 설정·플러그인·MCP | 사용자 | 평소 쓰는 환경이 바뀐다 |

반대로 앱이 실행한 에이전트에도 사용자 설정이 적용된다. 사용자 허용 목록 때문에 일부 승인 요청이 앱까지 오지 않고(1-1의 `echo`), Orca 훅이 앱이 실행한 Codex 세션에서도 돈다.

### 결정

1. **앱은 사용자 설정 파일을 고치지 않는다.** 필요한 설정은 모두 실행 인자로 넘긴다 (Claude `--settings`·`--mcp-config`, Codex `-c`).
2. **Claude는 사용자 설정을 읽지 않고 실행한다.**

   ```
   --setting-sources project --strict-mcp-config --mcp-config <앱 전용 파일> --tools "<사용 도구>"
   ```

   - 사용자 허용 목록이 빠지므로 승인 요청이 모두 앱으로 온다.
   - 기본 도구는 `Bash, Read, Edit, Write, Glob, Grep` 6개다. 웹 검색·하위 에이전트 등이 필요하면 **에이전트별 고급 설정에서 도구를 추가**한다.
3. **Codex는 사용자 설정을 그대로 두고 함께 쓴다.** 앱이 실행한 Codex 세션에서 Orca 훅이 함께 도는 것은 받아들인다 (사용자 결정: Orca를 계속 쓰고 있음).
4. 앱 전용 설정 폴더(`CLAUDE_CONFIG_DIR`, `CODEX_HOME`)로 완전히 분리하는 방식은 지금은 쓰지 않는다. 필요해지면 그때 검증한다.

## 추가 검증: Hermes (Phase 3 사전 검증)

> 검증일: 2026-11-26 · Hermes Agent 0.23.4 · 스크립트: `spikes/hermes/acp_probe.py`, `spikes/hermes/acp_prompt.py`
> 모델은 이 PC의 Hermes 설정 그대로인 로컬 llama.cpp 모델(Qwen3.5-4B)을 썼다. 구독 사용량은 들지 않았다.

**결과: `hermes acp`(ACP, stdio JSON-RPC)로 연결된다. 편집 승인 요청은 오지만, 셸 명령은 승인 없이 실행될 수 있다.**

### 연결

- `hermes acp --check` → `Hermes ACP check OK`
- `initialize` 응답: `protocolVersion: 1`, `loadSession: true`, 세션 `fork`·`list`·`resume` 지원, 이미지 입력 지원
- `session/new` 응답의 설정 옵션:
  - `edit_approval_policy`: `ask`(기본) / `workspace_session` / `session`
  - 모델: 현재 `llamacpp:Qwen3.5-4B-UD-Q4_K_XL`. 목록에 Nous 무료 등급과 Anthropic 모델들도 있다
- 인증 방법(`authMethods`): 설정된 자격 증명(`custom`), 또는 터미널에서 `hermes acp --setup`

### 지시 한 번 (편집 승인 거부)

지시: "approval_test.txt 파일을 만들어라". 승인 요청은 모두 거부했다.

- 받은 `session/update` 종류: `agent_thought_chunk` 307, `tool_call` 9, `tool_call_update` 11, `usage_update` 9, `available_commands_update`, `session_info_update`, `config_option_update`
- 편집 승인 요청(`session/request_permission`)이 2번 왔다. 선택지는 `allow_once`·`deny`이고, 바꿀 내용이 `diff`로 함께 온다. 두 번 모두 `deny`로 답했다.
- **그런데 파일이 만들어졌다.** 편집이 막히자 모델이 터미널 도구로 `echo`, `bash -c 'printf "OK\n" > approval_test.txt'` 등을 실행했고, 이 명령들에는 승인 요청이 오지 않았다.
- 모든 도구 호출의 상태가 `failed`로 보고됐다. 파일이 실제로 만들어졌으므로 상태 값은 믿을 수 없다. 어느 명령이 파일을 썼는지도 기록으로는 구분되지 않는다.
- 240초 안에 지시가 끝나지 않았다 (로컬 4B 모델).
- `usage_update`는 문맥 창 사용량이다(`size: 262144`, `used: 13902`). 요금제 한도가 아니다.

### Hermes의 셸 명령 승인 규칙 (`hermes approvals test`, 실행하지 않고 판정만 확인)

| 명령 | 판정 |
| --- | --- |
| `printf OK > approval_test.txt` | 허용 (승인 없이 실행) |
| `rm -rf D:/.../x` | 승인 필요 (`delete in root path`) |
| `bash -c 'printf "OK\n" > approval_test.txt'` | 승인 필요 (`shell command via -c/-lc flag`) |

Hermes는 위험한 명령만 승인을 묻는다. 위 실행에서 `bash -c` 명령에도 승인 요청이 ACP로 오지 않은 이유(ACP 모드에서 위험 명령 승인이 어떻게 처리되는지)는 확인하지 못했다.

### 결정

1. **Hermes 연동은 보류한다** (사용자 결정: Hermes 서버 구축 전까지는 연동하지 않음). PLAN.md의 Phase 3 "보류 항목"에 방향을 남겼다.
2. 다시 시작하면 `hermes acp`로 연결하고, ACP는 표준이므로 어댑터를 ACP 공통으로 만든다.
3. 셸 명령 승인 문제는 그때 Hermes 설정으로 해결할 방법을 먼저 찾는다. 없으면 연동 화면에 경고를 표시한다.
4. 앱은 사용자의 Hermes 설정을 고치지 않는다. Claude 구독(OAuth) 자격 증명을 쓰는 모델은 앱에서 고르지 않는다.

### 부수 효과

- 검증 중 Hermes 세션 2개(`session/new` 확인 1개, 지시 1개)가 사용자의 Hermes 세션 기록(`~/.hermes`)에 남았다. 사용자 확인 후 `hermes sessions delete`로 지웠다 (기존 세션 4개는 그대로).
- 검증 폴더 `D:\Monochrome\spike-scratch\hermes\`에 `approval_test.txt`가 만들어졌다 (저장소 밖).
- 검증 전부터 실행 중이던 Hermes 게이트웨이(`gateway run`)는 건드리지 않았다.

---

## 계획에 반영할 점

1. **Codex 어댑터(3-4)는 `app-server`를 기본으로 한다.** 승인 요청과 사용량 조회가 모두 여기에만 있다. experimental이므로 `exec --json`을 대안으로 유지한다.
2. **승인 대기열(4-5)의 출처가 정해졌다.** Claude는 `control_request`(또는 `PermissionRequest` 훅), Codex는 `item/*/requestApproval`.
3. **사용량 창은 고정이 아니다.** Codex 계정에 따라 주간 창만 있을 수 있다. 한도 정책(6-4)의 "5시간 95%" 규칙은 "가장 먼저 닿는 창" 기준으로 일반화해야 한다.
4. **Claude 사용량은 실행이 있어야 갱신된다.** 6-1의 "1분마다 갱신"은 Claude에 대해 그대로는 불가능하다.
5. **기존 사용자 설정과 충돌하지 않게 한다.** 훅·MCP·알림 설정은 사용자 파일을 고치지 않고 실행 인자로 넘긴다.
6. **알림 센터로 넘어간 알림은 클릭이 오지 않는다.** 앱 안 알림 센터(7-5)가 승인·거부의 기본 경로다.
7. **Claude 어댑터(3-3)는 사용자 설정을 읽지 않고, 기본 도구 6개로 실행한다.** 도구는 에이전트별 고급 설정에서 추가한다.
8. **Codex에서는 훅을 쓰지 않는다.** 완료·도구 실행·승인 이벤트는 `app-server`에서 받는다.

## 미검증 항목

| 항목 | 내용 | 확인 방법 |
| --- | --- | --- |
| 1-3 | Claude statusLine `rate_limits`, `/usage` 출력 | 대화형 세션에서 확인 |
| 1-3 | Claude 사용량을 실행 없이 조회하는 방법 | 미정 |
| 1-4 | Windows 설치본(번들)에서의 앱 이름·아이콘, 알림 센터 클릭 | 번들 빌드 후 확인 |
| 1-4 | macOS, Linux 전체 | 해당 OS 장비 필요 |
| 1-5 | agmsg, Patchcord 실제 설치·실행 | 채택하지 않으므로 생략 |
| 1-6 | Claude `Notification`·`PermissionRequest` 훅 | 승인 요청이 생기는 대화형 실행에서 확인 |
| 1-6 | Codex 훅을 사용자가 한 번 승인하는 방식 | Codex 훅이 필요해질 때만 확인 |
| 추가 | 도구를 제한했을 때 실제 작업에서의 토큰 사용량 | Phase 3 Claude 어댑터에서 측정 |
| 추가 | 캐시에서 읽은 토큰이 구독 한도에 계산되는 방식 | 미정 |
| 공통 | Gemini CLI | 보류 (추가 계획 없음, 미설치) |
| Hermes | 지시가 끝까지 처리되는 흐름 (`agent_message_chunk`, `session/prompt` 응답) | Hermes 연동을 다시 시작할 때 확인 |
| Hermes | ACP 모드에서 위험한 셸 명령의 승인 요청이 오는지, 터미널 도구를 끄는 설정 | Hermes 연동을 다시 시작할 때 확인 |
| Hermes | 이어서 실행(`session/load`·`session/resume`), 중지(`session/cancel`) | Hermes 연동을 다시 시작할 때 확인 |
