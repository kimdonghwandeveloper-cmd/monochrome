# Phase 4-1 에이전트 카드 검토 기록

작성일: 2026-11-26 · 브랜치: `feature/phase4-1-agent-cards` · 상태: 사용자 검토 대기.

## 구현 범위

- UI 기준 PDF 1페이지의 에이전트 카드 구성에 맞춰 이름, 아이콘·이니셜, 역할, 상태, 작업과 진행 단계, 한도 막대를 표시한다.
- 기존 `list_integrations`·`agent_history` 요청과 `agent_event`·`agents_changed` 이벤트를 사용한다. 데몬·DB·공통 통신 타입 변경은 없다.
- 현재 작업은 마지막 사용자 지시, 진행 단계는 실제 도구 실행·승인·턴 종료 상태다. 전체 단계 수가 제공되지 않으므로 `3/5 단계` 같은 수치는 만들지 않는다. 턴이 종료되면 마지막 지시와 종료 상태를 남긴다.
- 여러 승인 요청 중 일부만 해결된 경우 승인 대기를 유지한다. 새로운 세션에서는 이전 작업·승인을 비우고 사용량은 유지한다.
- 한도 창 중 사용률이 가장 높은 창을 표시한다. 초기화 시각이 지난 창은 PLAN.md 6-1 규칙에 따라 0으로 계산한다. 마지막 수집값임을 표시하고 80%·95% 기준으로 막대 색을 구분한다.
- Ollama는 한도 없음, 사용자 정의와 Codex exec 대안은 사용량 출처 없음, 미수집은 확인 전으로 표시한다.
- 기록 조회 중 수신한 이벤트를 버퍼링하고 조회 응답 뒤에 반영한다. 연결이 끊기면 과거 상태를 실행 중이라고 표시하지 않고 연결 끊김으로 표시한다.
- 4-2 이후 기능은 구현하지 않았다. main 병합·push·브랜치 삭제는 하지 않았다.

## 검증 결과

test 워크트리에서 작업 커밋을 detached HEAD로 체크아웃해 검증했다.

| 검사 | 결과 |
| --- | --- |
| `cargo.exe fmt --all -- --check` | 통과 |
| `cargo.exe clippy --locked --all-targets --all-features -- -D warnings` | 통과 |
| `cargo.exe test --locked --all-features` | 기존 Rust 테스트 53개 통과 |
| `npm ci` → `npm run build` | 타입 검사·빌드 통과, npm 감사 취약점 0 |
| `node --test tests/agent-card-state.test.mjs` (`app/`) | 카드 상태 테스트 6개 통과 |
| Headless Edge 화면 검증 | 조회 중 이벤트 경합, 최대 사용률, 한도 없음·출처 없음, 실시간 승인·완료·사용량, 연결 끊김 확인 |
| 화면 크기 | 1440px에서 카드 4열, 900px에서 가로 넘침 없음 확인 |
| 검증 후 `git status --short` | 출력 없음, 생성 TypeScript 변경 없음 |

Rust 검사는 기능 구현 커밋 `0cc5166`에서 통과했다. 이후 카드 폭과 meter 경고 색 속성만 바꾼 `96ce650`에서 프런트엔드 빌드·카드 테스트·화면 검증을 다시 통과했다. 이 문서와 PLAN.md의 진행 기록은 검증 후 추가했다.

카드 단위 테스트를 최초 한 번 develop 워크트리에서 실행한 것은 AGENTS.md의 테스트 위치 규칙을 지키지 못한 실행이다. 이후 정식 검증과 재검증은 모두 test 워크트리에서 수행했으며, test 워크트리의 코드는 수정하지 않았다.

## 제한과 산출물

화면 검증은 Tauri 연결과 WebSocket 응답을 모의로 공급했다. 실제 Tauri 앱에서 실 CLI를 실행하거나 새 사용량을 소비하는 검증은 이번에 하지 않았다. 실제 CLI 연동에 관한 기존 Phase 3 기록은 `docs/phase3-review.md`에 있다.

브라우저 검증 스크립트·의존성·스크린샷은 `D:/Monochrome/phase4-qa/`에 있다. `cards-desktop.png`, `cards-900.png`는 모의 데이터 화면이다. 원본 디자인 파일과 사용자 데이터는 변경하지 않았다.

## 변경 파일·라인

| 파일 | 라인 | 변경 |
| --- | --- | --- |
| `app/src/components/AgentCard.tsx` | 1–65 | 기록 조회·실시간 카드 표시 |
| `app/src/components/agentCardState.ts` | 1–68 | 상태 전이·최대 사용률 계산 |
| `app/src/pages/DashboardPage.tsx` | 1–43 | 연결 목록과 카드·추가 링크 |
| `app/src/styles.css` | 222–244 | 카드 배치·상태·한도 스타일 |
| `app/tests/agent-card-state.test.mjs` | 1–68 | 승인·세션 전환·도구·중지·한도 테스트 |
| `PLAN.md` | 180 | 사용자 검토 대기 기록 |
| `docs/phase4-1-review.md` | 전체 | 검증 결과와 제한 기록 |
