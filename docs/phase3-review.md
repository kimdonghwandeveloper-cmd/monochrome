# Phase 3 구현·검증 검토 기록

작성일: 2026-11-26 · 브랜치: `feature/phase3-agent-integration` · 상태: 사용자 검토 및 병합 승인 대기.

완료 판정을 대신하지 않는 구현·검증 기록이다. main 병합·push·브랜치 삭제는 하지 않았다.

## 구현 범위

| 계획 | 구현 |
| --- | --- |
| 3-1 | 데몬 내부 어댑터, 공통 이벤트, DB 세션 재개, 화면 이벤트 전파 |
| 3-2 | PATH 전체에서 exe 우선 탐색, cmd 래퍼 실행, CLI 버전·로그인 확인, 감지 결과를 settings에 저장 |
| 3-3 | Claude stream-json 유지 실행, 기본 도구 6개, 프로젝트 설정만 읽기, stdio 승인, 인증 HTTP 훅 대안, 한도·토큰 기록 |
| 3-4 | Codex app-server 유지 실행, thread 재개, 승인·샌드박스, turn/interrupt, 60초 한도 조회, exec 대안 |
| 3-6 | Ollama 모델 확인, 로컬 HTTP 대화, 한도 없음·모델 저장 폴더 안내 |
| 3-7 | 사용자 정의 명령의 실행 파일·인자 배열, 텍스트 출력, 중지, 역할·작업 폴더 설정 |
| 3-8 | 연결 추가·변경·삭제, 연결된 목록, 지시·결과·승인·한도 확인 화면 |
| 3-9 | PNG·JPEG·WebP 업로드·초기화, 데이터 폴더 icons 저장, 이니셜 대체 표시 |

Hermes(3-5)와 Gemini는 계획대로 보류한다. 사용자 전역 Claude·Codex 설정 파일과 인증 자격 증명은 변경하거나 추출하지 않았다.

## 자동 검증

test 워크트리를 작업 커밋의 detached HEAD로 바꿔 실행했다. Rust 테스트에서는 실제 에이전트 CLI나 모델을 호출하지 않는다.

| 명령 | 결과 |
| --- | --- |
| `cargo.exe fmt --all -- --check` | 통과 |
| `cargo.exe clippy --locked --all-targets --all-features -- -D warnings` | 통과 |
| `cargo.exe test --locked --all-features` | 53개 통과: 앱 2, 데몬 라이브러리 18, 데몬 실행 파일 2, 프로세스·아이콘 통합 3, 서버 통합 5, shared 23 |
| `npm ci` 후 `npm run build` (`app/`) | 통과: 타입 검사·Vite 빌드, npm 감사 취약점 0 |
| 테스트 뒤 `git status --short` | 출력 없음. 자동 생성 TypeScript와 Rust 타입 일치 |

Phase 1 실제 출력에서 필요한 필드만 남긴 JSONL로 파서를 검증한다. 승인·거부, 요청 id 0, 스레드 재개·중단, 창 길이·초→밀리초 변환, 토큰 기록, 알 수 없는 RPC 요청의 오류 응답을 확인했다. 실제 로컬 프로세스 테스트로 따옴표·&·한글의 인자 보존, 중복 실행·실행 중 삭제 거부, 중지·삭제, 아이콘 저장·초기화도 확인했다. HTTP 훅의 무인증 요청은 401, 훅 토큰은 맞지만 세션이 없는 요청은 400으로 거부된다.

발견한 clippy 경고는 develop에서 수정·커밋한 뒤 재검증했다. 검증 앱과 Vite가 파일을 사용하던 동안 Windows 파일 잠금으로 재빌드와 npm ci가 각각 한 번 차단됐다. 두 프로세스를 종료한 뒤 재실행해 통과했다. test 워크트리에서 코드를 수정하지 않았다.

## 실제 CLI·화면 확인

Windows 11, Claude Code 2.1.312, Codex CLI 0.163.0으로 모델 실행을 자동 테스트와 분리해 직접 확인했다.

| 확인 | Claude | Codex |
| --- | --- | --- |
| 화면에서 추가 | 공식 CLI 감지·등록 확인 | 공식 CLI 감지·등록 확인 |
| 화면에서 지시·응답 | `Reply UI_OK. Do not use tools.` → `UI_OK` | 같은 지시 → `UI_OK.` |
| 승인 요청·거부 | Write 요청 1건, 거부 후 `DENIED` | commandExecution 요청 1건, 거부 후 `DENIED` |
| 프로세스 종료 후 재개 | 같은 session_id, 이전 결과를 `DENIED`로 기억 | 같은 thread_id, 이전 결과를 `DENIED`로 기억 |
| 한도 저장 | five_hour 16%, seven_day 3%, 초기화 시각 저장 | primary 0%, 창 길이 10080분, 초기화 시각 저장 |
| 앱 종료 | 세션 stopped, 프로세스 정리 | 세션 stopped, 프로세스 정리 |

승인 거부·재개는 데몬 WebSocket 검증 클라이언트로, 등록·지시·응답 표시는 실제 Tauri 화면으로 확인했다. 검증 DB를 직접 조회해 응답·승인 해결 시각·한도·외부 세션 id가 기록된 것을 확인했다. 기본 승인 검증의 알림 2건은 모두 해결됐고 승인용 시험 파일은 생성되지 않았다.

Claude HTTP 대안도 실제 CLI로 별도 검증했다. WebSocket과 분리한 훅 전용 토큰을 자식 환경변수로 넘기고 앱 전용 설정 파일의 HTTP 헤더에서 참조했다. Write 요청 → 공통 승인 이벤트 → 거부 → CLI의 `DENIED` 응답 → DB 기록까지 확인했다.

도구 6개 설정으로 승인 거부까지 두 번 추론한 첫 Claude 검증은 input 4, cache creation 8699, cache read 8557, output 102였다. 입력·캐시 생성만 합하면 8703이고 캐시 읽기까지 포함하면 17260이다. 서로 다른 실행·캐시 상태의 수치를 동일 비용으로 비교하지 않는다. 화면의 도구 없는 1회 응답은 input 2, cache creation 2405, cache read 5287, output 7이었다.

원본 실행 산출물은 저장소 밖 D 드라이브에 있다.

- `D:/Monochrome/phase3-qa/`: CLI 승인·재개 기록과 DB
- `D:/Monochrome/phase3-hook-qa/`: HTTP 대안 기록과 DB
- `D:/Monochrome/phase3-ui-data/`: 실제 화면 검증 DB
- `D:/Monochrome/test/target/`: 빌드·테스트 산출물

검증용 앱·데몬·Vite 서버는 종료했다. 사용자의 실제 데이터 폴더는 이 검증에 사용하지 않았다.

## 제한과 미검증 사항

- Ollama 서버에는 모델이 0개다. 빈 모델 안내와 연결 거부를 확인했으며 실모델 대화는 미검증이다. 모델을 내려받지 않았다. 사용 전 OLLAMA_MODELS를 D 드라이브로 설정해야 한다.
- Codex가 CP949를 UTF-8로 잘못 해석해 U+FFFD로 치환한 문자열은 원문 바이트가 없어 복원할 수 없다. 임의 변환 대신 해당 출력에 복원 불가 안내를 붙인다. Python 자식 출력에는 UTF-8 환경을 지정하지만 PowerShell의 모든 명령 출력까지 고쳐진 것은 아니다. 한글 명령 출력의 완전한 해결은 남아 있다.
- Codex exec 대안은 Phase 1 실제 출력 기반 파서 테스트로 검증했다. 이번 데몬의 실제 모델 실행·재개는 app-server 기본 경로로 확인했다. exec에는 승인·한도 조회가 없고 현재 sandbox_mode를 실행 인자로 재적용한다.
- cmd 전용 설치는 테스트용 래퍼의 실제 실행으로 확인했다. 실제 설치된 CLI는 exe다. 셸 확장 문자가 포함된 cmd 인자는 거부하므로 해당 작업 경로나 모델 인자는 exe CLI가 필요하다.
- 사용자 정의 프로그램이 스스로 셸 해석을 하거나 외부 명령을 실행하는 것은 그 프로그램의 동작이다. 앱은 프롬프트를 셸 문자열로 합치지 않는다. 사용자 정의 에이전트에 앱의 승인·샌드박스·한도 조회 기능을 제공하지 않는다.
- HTTP 대안의 120초 만료·프로세스 종료 경로는 코드로 처리하지만 실제 CLI를 120초 대기시키는 수동 검증은 하지 않았다.
- 아이콘 저장·초기화는 자동 통합 테스트로 확인했다. 실제 OS 파일 선택 대화상자를 통한 업로드는 수동 검증하지 않았다.
- 검증 OS는 Windows다. 다른 OS의 자식 프로세스 전체 정리는 Windows Job과 동등하게 구현한 상태가 아니다.
- 작업 보드, 항상 허용, 승인 대기열 전체 UI, PTY 터미널 등 Phase 4 이후 범위는 추가하지 않았다.

## 확인한 프로토콜 자료

- [공식 Codex App Server 문서](https://learn.chatgpt.com/docs/app-server): 초기화, 스레드·턴, 승인 RPC. 설치된 CLI 스키마와 Phase 1 출력으로 실행 형식을 확인했다.
- [Claude Code 훅 참조](https://code.claude.com/docs/en/hooks): PermissionRequest 응답, HTTP headers·allowedEnvVars. 토큰은 자식 환경변수에서 보간하며 사용자 설정에 넣지 않는다.

## 수정 파일과 라인

아래는 main 대비 변경한 최종 파일의 라인이다. 새 파일은 전체 범위를 기재했고 TypeScript 생성 파일은 Rust에서 재생성했다. 삭제만 있는 변경은 남은 위치를 표시한다.

| 파일 | 변경 라인 |
| --- | --- |

| `Cargo.lock` | 398-403, 1163-1175, 1195, 1199, 1487-1502, 2031-2036, 2142, 2147, 2157, 2794-2849, 2917-2925, 3000-3040, 3071, 3075-3088, 3128-3162, 3706-3711, 3881, 4205-4214, 4575-4580, 4766-4778, 4880-4888, 5077-5086, 5104-5126, 5153-5158, 5165-5170, 5177-5188, 5195-5200, 5207-5212, 5219-5224, 5231-5236, 5405-5410 |
| `Cargo.toml` | 16 |
| `PLAN.md` | 153-154, 297 |
| `app/src/components/AgentForm.tsx` | 1-61 |
| `app/src/components/AgentSession.tsx` | 1-86 |
| `app/src/daemon.ts` | 24, 151-156 |
| `app/src/pages/AddAgentPage.tsx` | 1-7, 9, 11-42 |
| `app/src/pages/IntegrationsPage.tsx` | 1-7, 9, 11-60 |
| `app/src/shared/Agent.ts` | 1-11 |
| `app/src/shared/AgentConfig.ts` | 1-8 |
| `app/src/shared/AgentEvent.ts` | 1-7 |
| `app/src/shared/AgentEventBody.ts` | 1-7 |
| `app/src/shared/AgentSettings.ts` | 1-16 |
| `app/src/shared/DaemonEvent.ts` | 2, 11 |
| `app/src/shared/Detection.ts` | 1-7 |
| `app/src/shared/PermissionMode.ts` | 1-6 |
| `app/src/shared/Request.ts` | 2, 7 |
| `app/src/shared/ResponseBody.ts` | 2-3, 6-7, 16 |
| `app/src/shared/Sandbox.ts` | 1-6 |
| `app/src/shared/UsageWindow.ts` | 1-6 |
| `app/src/styles.css` | 190-220 |
| `daemon/Cargo.toml` | 26-30 |
| `daemon/src/agents/detection.rs` | 1-228 |
| `daemon/src/agents/mod.rs` | 1-878 |
| `daemon/src/agents/process_group.rs` | 1-63 |
| `daemon/src/agents/protocol.rs` | 1-442 |
| `daemon/src/agents/tests.rs` | 1-240 |
| `daemon/src/db.rs` | 102-112, 198 |
| `daemon/src/lib.rs` | 3, 8 |
| `daemon/src/main.rs` | 105-109, 111-119, 121-122, 124, 133, 148-153 |
| `daemon/src/repository.rs` | 1-236 |
| `daemon/src/server.rs` | 12-13, 15, 28-29, 34-35, 58, 62-85, 126, 138-146, 195 |
| `daemon/tests/agents.rs` | 1-251 |
| `daemon/tests/fixtures/claude.jsonl` | 1-6 |
| `daemon/tests/fixtures/codex-exec.jsonl` | 1-6 |
| `daemon/tests/fixtures/codex.jsonl` | 1-7 |
| `daemon/tests/server.rs` | 35-40, 42-43, 45, 150-172 |
| `docs/architecture.md` | 1, 71, 84-85, 92, 105-117 |
| `shared/examples/export_types.rs` | 1-11 |
| `shared/src/agents.rs` | 1-155 |
| `shared/src/lib.rs` | 14-16, 34, 44, 54-83, 128-142, 157, 166-169 |
| `docs/phase3-review.md` | 1-131 |
