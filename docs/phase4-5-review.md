# Phase 4-5 승인 대기열 검토 기록

작성일: 2026-11-26 · 브랜치: `feature/phase4-5-approval-queue` · 상태: 사용자 검토 대기

최신 develop/main에서 작업 브랜치를 만들고 4-4 브랜치를 fast-forward로 포함했다. 4-1~4-4 변경에 의존한다. main 병합·push·브랜치 삭제는 하지 않았다. 작업 보드의 수동 검토→완료 방식과 기존 조작은 유지한다.

## 구현 범위

- 작업 현황 상단에 전체 승인 대기열을 배치했다. 먼저 도착한 요청부터 표시하고 에이전트별로 필터링한다. 에이전트 카드에는 대기열로 이동하는 링크를 표시한다.
- 에이전트 이름·작업 폴더·요청 시각·명령·대상 경로·사유와 입력 JSON을 확인할 수 있다. 본문은 텍스트로 표시하며 표시 한도 65,536자를 넘으면 생략 안내를 제공한다. 저장한 원문은 유지한다.
- 연동 화면의 에이전트별 승인 UI도 같은 대기열 컴포넌트를 사용한다. 해당 에이전트의 요청만 표시한다.
- 한 번 승인·거부·항상 허용(현재 CLI 세션)을 처리한다. 항상 허용은 범위를 표시하고 확인창에서 선택한 뒤 전달한다. 영구 사용자 설정 파일은 변경하지 않는다.
- Claude stdio와 HTTP PermissionRequest 훅은 요청한 도구의 `addRules`·`destination: session`을 전달한다. 같은 도구의 모든 호출에 적용하며 프로세스 재시작 후 다시 확인한다. 권한 우회 모드나 전체 도구 허용으로 전환하지 않는다.
- Codex는 `acceptForSession`을 지원하는 요청만 항상 허용을 제공한다. `availableDecisions`에서 지원하지 않는 결정은 숨기고 서버에서도 거부한다. 거부 대신 cancel만 제공하면 cancel로 응답한다. 영구 execpolicy 수정은 제공하지 않는다.
- Codex 카드에는 현재 샌드박스와 승인 후에도 접근 제한이 유지된다는 안내를 표시한다.
- DB의 기존 미처리 승인 알림을 조회하며 추가 스키마 변경은 없다. 저장 알림 id·실행 상태를 응답 직전에 재검증하므로 다른 에이전트의 같은 요청 번호나 이전 실행의 요청을 혼동하지 않는다. 이미 처리된 요청의 중복 응답을 거부한다.
- 여러 승인 중 하나만 응답해도 남은 요청이 있으면 세션을 waiting으로 유지한다. 중지·일시정지·턴 종료·데몬 복구 시 기존 승인 알림을 정리한다. 결정 종류는 알림 payload에 기록한다.
- 실시간 이벤트·재연결·15초 재조회로 목록을 복구한다. 조회 실패·연결 끊김 중에는 응답 버튼을 비활성화한다. 실행 맵→훅 잠금 순서를 통일했다.

## 자동 검증

test 워크트리에서 작업 커밋을 detached HEAD로 체크아웃했다. test 워크트리의 코드는 수정하지 않았다.

| 검사 | 결과 |
| --- | --- |
| `cargo.exe fmt --all -- --check` | 통과 |
| `cargo.exe clippy --locked --all-targets --all-features -- -D warnings` | 통과 |
| `cargo.exe test --locked --all-features` | Rust 77개 통과: 앱 2, 데몬 라이브러리 28, 데몬 실행 파일 2, 프로세스 통합 10, 서버 통합 5, shared 30 |
| `npm ci` 후 `npm run build` | 타입 검사·빌드 통과, npm 감사 취약점 0 |
| `node --test app/tests/agent-card-state.test.mjs app/tests/activity-log-state.test.mjs app/tests/task-board-state.test.mjs app/tests/approval-queue-state.test.mjs` | 21개 통과: 카드 7, 활동 로그 7, 보드 3, 승인 대기열 4 |
| 검사 후 `git status --short` | 출력 없음, 생성된 TypeScript와 Rust 정의 일치 |

새 Rust 검사는 에이전트 간 요청 번호 중복·알림 id 재사용 차단·복수 승인 상태·일시정지·재시작 복구·CLI 범위·원래 입력과 RPC id 보존을 다룬다. Manager의 HTTP 훅 대기와 큐 응답도 연결해 승인·거부·세션 허용·중복 응답 거부를 확인한다. 화면 상태 검사는 정렬·텍스트 표시·표시 한도·명령과 경로 요약을 확인한다.

Rust 필수 검사와 최종 화면 빌드·상태 검사는 `21ffa57`에서 통과했다. 이 검토 문서와 PLAN.md는 검사 후 추가했다.

## 실제 CLI·화면 검증

Orca 내장 브라우저에서 test 워크트리의 Vite와 실제 Rust 데몬을 연결했다. Tauri 연결 정보만 격리된 loopback 시험 브리지로 공급했다. WebSocket·승인 요청·DB·CLI 응답은 실제 경로를 사용했다. 사용자의 앱은 검증 전 종료했고 `D:/Monochrome/data`와 사용자 작업 파일은 수정하지 않았다.

| 실제 검사 | 결과 |
| --- | --- |
| Claude와 Codex 동시 요청 | 전체 대기열·에이전트 필터·원문·샌드박스 안내 표시 |
| 화면 재시작 | 미처리 알림 id와 요청 목록 복원 |
| 항상 허용 확인창 취소 | 요청 유지, 실행 승인 없음 |
| Claude stdio의 Write 세션 허용 | 첫 요청 승인 후 두 번째 Write는 추가 승인 없이 성공 |
| 처리한 알림 재승인 | 거부 |
| Codex 읽기 전용 상태에서 한 번 승인 | 승인 응답 전달 후에도 파일 생성 실패, 샌드박스 유지 |
| Claude HTTP 훅 거부 | 대상 파일 미생성, 본문의 `<script>` 비실행 |
| HTTP 훅 한 번 승인→다음 요청 | 다시 승인 요청 발생 |
| HTTP 훅 현재 세션 허용→다음 요청 | 다음 Write는 추가 승인 없이 성공 |
| Claude 실행 프로세스 재시작 | 같은 도구도 다시 승인 요청 발생 |
| 승인 대기 중 일시정지→재개→중지 | 오래된 요청 제거, 재개 후 새 알림 발급, 중지 후 제거 |
| 연동 화면의 Codex 거부 | 해당 에이전트 요청만 표시, cancel 결정 전달·파일 미생성·정상 턴 종료 |
| 1400px·900px | 읽을 수 있는 배치, 가로 넘침 없음 |

산출물은 `D:/Monochrome/phase4-5-qa/`에 있다. `browser-checks.json`은 검증 결과, `queue-final-1400.png`·`queue-final-900.png`는 최종 화면, `run-1795673079052/events.json`은 실제 CLI 이벤트다. 시험 탭·Vite·브리지·데몬은 검증 후 종료했다.

## 제한과 사용자 검토

- 실제 Tauri 창에서 사용자가 승인 대기열을 조작하는 검토는 대기 중이다.
- 항상 허용은 현재 CLI 세션 범위다. 영구 정책 관리·규칙 편집·일괄 승인은 제공하지 않는다. 실제 검증한 Codex 명령 요청은 accept/cancel만 제공해 항상 허용을 노출하지 않았다. Codex의 acceptForSession 응답은 명령·파일 변경 프로토콜 테스트와 설치 CLI 스키마로 확인했으며 실제 파일 변경 세션 허용은 별도 수동 검토가 필요하다.
- 승인 거부는 요청의 도구 실행을 거부하는 동작이다. 에이전트가 이후 다른 방법을 시도하는지는 CLI·모델의 동작을 따른다. 전체 실행 중단은 기존 중지 버튼을 사용한다.
- 터미널(4-6), 작업 보드 조작 개편, Phase 5 에이전트 간 소통은 이번 단계에 포함하지 않았다.

참조: [Claude SDK 권한 응답·세션 규칙](https://code.claude.com/docs/en/agent-sdk/typescript#permissionresult). Codex는 설치된 CLI의 `app-server generate-json-schema` 결과(`codex-schema/`)를 기준으로 확인했다.

## 수정 파일·라인 (4-4 대비)

| 파일 | 변경 후 라인 | 변경 |
| --- | --- | --- |
| `app/src/components/ApprovalQueue.tsx` | 1–84 | 전체·에이전트별 승인 대기열과 응답 |
| `app/src/components/approvalQueueState.ts` | 1–31 | 알림 정렬·입력 표시·명령과 경로 요약 |
| `app/src/components/AgentCard.tsx` | 68 | 승인 대기열 이동 링크 |
| `app/src/components/AgentSession.tsx` | 8, 68–75 | 세션 화면에 공통 승인 UI 연결 |
| `app/src/pages/DashboardPage.tsx` | 8, 57, 64 | 전체 대기열 배치·후속 단계 표시 |
| `app/src/styles.css` | 306–320 | 승인 카드·긴 본문·반응형 배치 |
| `app/tests/approval-queue-state.test.mjs` | 1–30 | 정렬·텍스트·요약 테스트 |
| `app/src/shared/ApprovalDecision.ts`, `PendingApproval.ts` | 전체 | Rust에서 생성된 승인 타입 |
| `app/src/shared/Request.ts`, `ResponseBody.ts` | import·요청·응답 정의 | 대기열 조회·알림 id 기반 응답 타입 생성 |
| `daemon/src/approvals.rs` | 1–217 | 미처리 조회·세션 허용 범위·결정 기록·단위 검사 |
| `daemon/src/agents/mod.rs` | 7, 36–37, 53, 157–176, 185–196, 375–391, 461–527, 1069–1076 | 대기열 요청·재검증·잠금 순서·훅과 stdio 결정 전달 |
| `daemon/src/agents/protocol.rs` | 16–22, 93, 144–173, 254, 364–401, 477–481 | CLI 기본·세션 승인 및 cancel 대안 |
| `daemon/src/agents/tests.rs` | 13–186 | 네이티브 승인 프로토콜·훅 대기 연결 검사 |
| `daemon/src/repository.rs` | 157 | 남은 승인 요청에 따라 waiting 유지 |
| `daemon/src/lib.rs` | 4 | 승인 모듈 등록 |
| `shared/src/agents.rs` | 168–201 | 승인 결정·미처리 알림 타입 |
| `shared/src/lib.rs` | 87–94, 159–160, 180–181 | 대기열 요청·응답 정의 |
| `PLAN.md` | Phase 4-5 항목 | 사용자 검토 대기 기록 |
| `docs/phase4-5-review.md` | 전체 | 이 검토 기록 |
