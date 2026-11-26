# Phase 4-2 실행 제어 검토 기록

작성일: 2026-11-26 · 브랜치: `feature/phase4-2-execution-controls` · 상태: 사용자 검토 대기.

최신 develop/main에서 작업 브랜치를 만든 뒤 4-1 브랜치를 fast-forward로 포함했다. 이 브랜치는 아직 main에 병합하지 않은 4-1에 의존한다. main 병합·push·브랜치 삭제는 하지 않았다.

## 구현 범위

- 작업 현황 카드와 기존 연동 화면에서 같은 컴포넌트로 지시·일시정지·재개·중지를 제공한다. 지시 오류 시 입력을 보존하고, 연결 끊김·기록 로딩·요청 처리 중에는 제어를 비활성화한다.
- 지시는 기존 세션을 이어 실행한다. 빈 지시·중복 턴은 데몬에서 거부한다. 새 지시는 이전 일시정지 작업을 대체한다.
- 일시정지는 현재 턴을 중단하고 실행 프로세스를 정리한 뒤 재개 의도를 `Paused` 이벤트로 저장한다. 기록·화면 재조회·데몬의 비정상 종료 복구에서도 이 의도가 유지된다.
- 재개는 일시정지한 세션에만 허용한다. Claude는 저장된 외부 세션으로 `--resume`, Codex는 `thread/resume`을 사용한다. 이전 지시와 함께 기존 대화·파일을 확인하고 이미 한 일을 반복하지 말라는 지시를 전달한다. 반복 재개 시 안내문이 누적되지 않게 했다.
- 사용자 정의 명령은 저장된 마지막 지시를 인자로 처음부터 다시 실행한다. 이 차이는 화면에 표시한다. Ollama는 기존 메시지 기록을 포함한 새 HTTP 요청으로 이어 실행한다.
- Codex 중단은 먼저 `turn/interrupt`를 시도하고, 완료 이벤트를 최대 2초 기다린 뒤 프로세스를 정리한다. 턴 id가 없거나 중단을 지원하지 않는 CLI는 바로 프로세스를 정리한다. Windows에서는 Job을 닫아 CLI가 띄운 하위 프로세스도 정리한다.
- 중지는 실행을 끝내거나 일시정지 작업의 재개 대기를 해제한다. 완료된 과거 대화를 삭제하지 않는다. 중지 뒤 `resume_agent`는 거부하지만 새 지시는 보낼 수 있다.
- 일시정지·중지 응답은 프로세스 정리와 상태 저장 후 보낸다. 기존 승인 대기와 HTTP 훅도 해제하며 새 세션에서 이전 승인을 재사용하지 않는다.
- PDF의 전체 일시정지 버튼은 클릭 당시 확인된 실행 중·시작 중·승인 대기 카드만 대상으로 한다. 일부 요청이 실패하면 이름과 오류를 표시하며 남은 실행을 재시도할 수 있다.
- 일시정지한 작업이 있는 동안 연결 설정 변경을 거부한다. 작업 폴더를 바꾼 상태로 이전 지시를 잘못 재개하지 않도록 먼저 재개 또는 중지해야 한다. 아이콘 변경은 가능하다.
- DB 스키마는 변경하지 않았다. `sessions.status`는 실행 프로세스가 종료됐으므로 `stopped`, 사용자에게 보이는 재개 대기는 `agent_events`의 `Paused`로 구분한다.

## 자동 검증

test 워크트리의 detached HEAD에서 검사했다. test 워크트리 코드는 수정하지 않았다.

| 검사 | 결과 |
| --- | --- |
| `cargo.exe fmt --all -- --check` | 통과 |
| `cargo.exe clippy --locked --all-targets --all-features -- -D warnings` | 통과 |
| `cargo.exe test --locked --all-features` | Rust 테스트 57개 통과: 앱 2, 데몬 라이브러리 19, 데몬 실행 파일 2, 프로세스·아이콘 통합 6, 서버 통합 5, shared 23 |
| `npm ci` 후 `npm run build` | 타입 검사·빌드 통과, npm 감사 취약점 0 |
| `node --test tests/agent-card-state.test.mjs` (`app/`) | 7개 통과 |
| Headless Edge 실행 제어 검증 | 개별 제어, 처리 중 중복 클릭 방지, 재조회 일시정지 복원, 실패 시 지시 보존, 사용자 정의 재실행 안내, 전체 일시정지 일부 실패·재시도, 연결 끊김 비활성화 통과 |
| 기존 4-1 화면 회귀 | 이벤트 경합·최대 사용률·상태 갱신·900px 가로 넘침 검사 통과 |
| 테스트 후 `git status --short` | 출력 없음, Rust에서 생성한 TypeScript와 커밋된 타입 일치 |

새 Rust 테스트는 사용자 정의 프로세스를 실제로 실행해 같은 세션·같은 지시로 재개, 중복 재개 거부, 중지 후 재개 거부, 새 지시 수락, 일시정지 중 설정 변경 거부, Windows 하위 프로세스 정리를 검증한다. 저장소 테스트는 일시정지의 재시작 복구와 승인 해결 시각·외부 세션 id 보존을 검증한다.

구현 커밋 `96b2b9d`에서 최초 자동 검증과 실제 CLI 검증을 통과했다. 전체 일시정지·설정 보호·하위 프로세스 테스트를 추가한 `d40ec95`에서 필수 Rust 검사, 프런트엔드 빌드, 상태 테스트와 브라우저 검증을 다시 통과했다. 이 문서와 PLAN.md 기록은 검증 후 추가했다.

## 실제 CLI 검증

별도의 D 드라이브 작업·데이터 폴더에서 실제 공식 Claude·Codex CLI와 데몬 WebSocket을 사용했다. 모델 실행은 자동 Rust 테스트와 분리했다.

| 검사 | Claude | Codex |
| --- | --- | --- |
| 실행 중 일시정지 | 통과 | 통과 |
| 같은 내부 세션 id로 재개 | 통과 | 통과 |
| 같은 외부 session/thread id로 재개 | 통과 | 통과 |
| 재개 후 실행 중지 | 통과 | 통과 |
| 중지 후 재개 요청 거부 | 통과 | 통과 |
| 최종 DB 상태 | stopped | stopped |

시험 지시는 30초 대기 후 고정 문자열을 출력하는 셸 명령이며 파일 편집은 지시하지 않았다. 승인 요청은 각 CLI에서 1건씩 기록됐고, 검증 후 미해결 승인 요청은 0건이었다. 승인 허용 요청은 보내지 않았다. 검증 데몬은 종료했다.

산출물은 `D:/Monochrome/phase4-qa/`에 있다.

- `native-controls.mjs`, `native-controls-1795666333174/summary.json`: 실제 CLI 검증과 요약. 같은 폴더 아래 별도 작업·데이터 폴더를 사용했다.
- `controls-ui.mjs`, `controls-paused.png`: 모의 데몬으로 화면 제어 검증.
- `cards-ui.mjs`, `cards-desktop.png`, `cards-900.png`: 4-1 화면 회귀 검증.

## 제한

- OS 프로세스를 동결하는 방식이 아니다. 중단된 명령 자체의 실행 위치에서 이어지는 것은 보장하지 않으며, 이미 수행한 파일 변경을 되돌리지 않는다. CLI는 대화·파일 상태를 참고해 다음 턴을 시작한다.
- 실제 Tauri 창에서 버튼을 누르는 수동 검증은 하지 않았다. 화면은 Headless Edge와 모의 연결로, 실제 CLI 동작은 데몬 WebSocket으로 각각 검증했다.
- Ollama는 설치 모델이 없어 실제 대화·재개를 검증하지 않았다. Codex exec 대안의 이번 제어는 공통 프로세스 종료 경로를 사용하며 실제 모델 재개는 app-server 기본 경로로 검증했다.
- 하위 프로세스 정리 검증은 Windows 대상이다. 다른 OS의 기존 제한은 유지한다.
- 활동 로그(4-3), 작업 보드(4-4), 승인 대기열 전체 UI·항상 허용(4-5), 터미널(4-6)은 구현하지 않았다.

## 수정 파일·라인 (4-1 대비)

| 파일 | 변경 후 라인 | 변경 |
| --- | --- | --- |
| `app/src/components/AgentExecutionControls.tsx` | 1–40 | 공통 실행 제어·지시 입력·오류 보존 |
| `app/src/components/AgentCard.tsx` | 6, 9, 45–47, 68 | 카드 제어와 전체 일시정지용 상태 보고 |
| `app/src/components/AgentSession.tsx` | 7, 24, 35–48, 62–65, 83 | 공통 제어 사용·일시정지·기록 로딩 처리 |
| `app/src/components/agentCardState.ts` | 25–29, 71 | 일시정지 상태 전이·한국어 표시 |
| `app/src/pages/DashboardPage.tsx` | 2, 15–29, 49–58 | 전체 일시정지·부분 실패 표시 |
| `app/src/styles.css` | 223–224, 246–253 | 전체 제어 배치·일시정지·지시 입력 스타일 |
| `app/src/shared/AgentEventBody.ts` | 7 | Rust에서 생성한 Paused 타입 |
| `app/src/shared/Request.ts` | 7 | Rust에서 생성한 pause/resume 요청 |
| `app/tests/agent-card-state.test.mjs` | 69–84 | 일시정지·재개·중지 상태 회귀 |
| `daemon/src/agents/mod.rs` | 29–32, 219–225, 254–278, 396–522, 858–948, 992–1002 | 요청·재개·종료 확인·Codex 중단 대기·Ollama 취소 |
| `daemon/src/repository.rs` | 134–140, 176, 183–201 | 일시정지 저장·승인 정리·재개 지시 조회 |
| `daemon/src/agents/tests.rs` | 241–316 | 일시정지 기록 복구·외부 세션 보존 테스트 |
| `daemon/tests/agents.rs` | 252–459 | 실제 프로세스 제어·경계·하위 프로세스 정리 테스트 |
| `shared/src/agents.rs` | 117–118 | Paused 이벤트 정의 |
| `shared/src/lib.rs` | 71–74 | PauseAgent·ResumeAgent 요청 정의 |
| `PLAN.md` | Phase 4-2 항목 | 사용자 검토 대기 기록 |
| `docs/phase4-2-review.md` | 전체 | 이 검토 기록 |
