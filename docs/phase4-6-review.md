# Phase 4-6 에이전트 터미널 검토 기록

작성일: 2026-11-27 · 브랜치: `feature/phase4-6-agent-terminal` · 최신 상태: 사용자 테스트 확인·Phase 4 main 병합 승인

사용자 검토 결과: 실제 앱에서 라면 제조법 지시·파일 생성 승인·응답·턴 종료를 확인했다. 이어 OVHcloud VPS 구성 화면 이미지를 첨부해 질문했고, 에이전트가 선택한 구성과 위치 미제공 상태를 이미지 내용에 맞게 설명했다. 사용자가 Phase 4 테스트 마무리와 main 병합을 승인했다. 아래 사용자 검토 대기·병합 미실시 표시는 구현 당시 기록이다. 작업 보드 조작 편의성과 Markdown 표시는 후속 개선으로 남긴다.

최신 develop/main에서 작업 브랜치를 만들고 4-5 브랜치를 fast-forward로 포함했다. 4-1~4-5 변경에 의존한다. main 병합·push·브랜치 삭제는 하지 않았다. 사용자는 4-5 승인이 정상 작동한다고 보고했으며, 이를 main 병합 승인으로 해석하지 않았다.

## 사용자와 정한 범위

출력 화면을 띄워두고 하단에 입력창·이미지 추가·전송 버튼을 제공한다. 입력은 기존 에이전트 지시 통로에 연결한다. 기존 계획의 portable-pty를 이용한 자유 키 입력·대화형 CLI 메뉴 제어는 이번 범위에서 제외한다. xterm.js는 현재 실행의 구조화된 이벤트를 출력한다. 별도 CLI 프로세스를 추가로 실행하지 않는다.

## 구현 범위

- 사이드바에 터미널을 추가하고 에이전트 카드에 터미널 열기 링크를 제공했다. 선택한 에이전트는 URL의 hash 경로에 보존한다.
- xterm.js와 FitAddon으로 출력·스크롤·창 크기 변경을 처리한다. 최근 세션의 최신 200개 이벤트를 저장 id 순으로 복원하고 실시간 이벤트와 합친다. 중복 id를 제거하며 세션 전환 시 이전 출력을 분리한다.
- 사용자 지시·에이전트 응답·도구 호출·승인·오류·종료를 표시한다. 제어 문자·ESC·OSC를 제거해 평문으로 출력한다. 한 이벤트의 표시를 16,384자로 제한하며 원본은 변경하지 않는다. 세부 토큰 사용량 이벤트는 출력에서 생략한다.
- 하단 입력창은 여러 줄·붙여넣기·Enter 줄바꿈·Ctrl+Enter 전송을 지원한다. 텍스트의 앞뒤 공백과 개행은 전송 시 유지한다. 한글 조합 중 Ctrl+Enter는 전송하지 않는다.
- 에이전트를 전환해도 화면에 머무는 동안 각 에이전트의 초안과 첨부를 유지한다. 전송 요청 실패 시 내용을 보존하고, 요청이 수락되면 입력과 첨부를 비운다. 실행 중에도 작성할 수 있지만 현재 턴이 끝나야 전송할 수 있다.
- PNG·JPEG·WebP 파일 선택과 클립보드 이미지 붙여넣기, 미리보기·제거를 지원한다. 최대 3개, 개당 2 MiB, 합계 4 MiB로 제한하며 서버에서도 개수·용량·base64·파일 서명을 검사한다.
- 이미지는 데몬 데이터 폴더의 `attachments/`에 서버가 만든 id로 보관한다. 사용자 파일명은 경로에 사용하지 않는다. 이벤트에는 메타데이터만 남긴다. 거절된 전송의 파일은 정리하고 연결 삭제 시 해당 에이전트가 참조한 첨부를 삭제한다.
- Claude에는 text+image/base64 블록, Codex app-server에는 text+image/data URL을 전달한다. Codex 초기화 중인 첨부도 첫 턴까지 보존한다. 다음 메시지에는 이전 첨부를 임의로 다시 붙이지 않는다.
- 일시정지 재개 시 마지막 사용자 메시지의 첨부를 다시 읽는다. 파일이 없거나 변경됐으면 명시적으로 실패한다. 읽을 때도 용량을 제한한다.
- 터미널의 일시정지·재개·중지와 해당 에이전트의 승인 대기열은 기존 실행 상태를 사용한다. 표시 이력이 잘려도 실제 전송 가능 여부는 DB의 세션 상태로 판단한다.
- 터미널 화면은 필요할 때 지연 로딩한다. npm 의존성과 캐시는 D 드라이브 워크트리에만 설치했다. DB 스키마는 v3을 유지한다.

## 자동 검증

test 워크트리에서 작업 커밋을 detached HEAD로 체크아웃했다. test 워크트리의 코드는 수정하지 않았다. 최종 기능 커밋 `e0151dc` 기준이다.

| 검사 | 결과 |
| --- | --- |
| `cargo.exe fmt --all -- --check` | 통과 |
| `cargo.exe clippy --locked --all-targets --all-features -- -D warnings` | 통과 |
| `cargo.exe test --locked --all-features` | Rust 84개 통과: 앱 2, 데몬 라이브러리 32, 데몬 실행 파일 2, 프로세스 통합 10, 서버 통합 5, shared 33 |
| `npm ci` 후 `npm run build` | 타입 검사·빌드 통과, npm 감사 취약점 0 |
| `node --test tests/*.test.mjs` (`app/`) | 24개 통과: 카드 7, 활동 로그 7, 보드 3, 승인 4, 터미널 3 |
| 검사 후 `git status --short` | 출력 없음, 생성된 TypeScript와 Rust 정의 일치 |

새 Rust 검사는 이미지 형식·파일명과 저장 경로 분리·보관/읽기/정리·연결별 삭제·Claude/Codex 입력 형식·초기화 중 첨부 유지·다음 턴 첨부 해제·출력 200건 제한·일시정지 첨부 보존을 다룬다. 화면 상태 검사는 저장 id 병합·최신 세션·제어 코드 제거·표시 생략·이미지 형식과 개수·4 MiB 경계를 확인한다.

## 실제 CLI·화면 검증

Orca 내장 브라우저에서 test 워크트리의 Vite와 실제 Rust 데몬을 연결했다. Tauri 연결 정보만 loopback 시험 브리지로 공급했고 WebSocket·DB·프로세스·이미지 전송은 실제 경로를 사용했다. `D:/Monochrome/phase4-6-qa/`의 격리된 데이터·작업 폴더를 사용했으며 사용자 데이터와 작업 파일은 수정하지 않았다.

| 검사 | 결과 |
| --- | --- |
| 사용자 정의 명령에 여러 줄·한글·공백·메타문자 전송 | Ctrl+Enter 전송, 원문 유지, 셸 코드로 해석하지 않음 |
| 에이전트 전환 | 각 초안 유지, 미지원 연결의 이미지 첨부 비활성화 |
| 실행 중 다음 내용 작성 | 작성 유지, 전송 비활성화, 서버의 중복 지시 거부 |
| 일시정지→재개→중지 | 실제 프로세스 상태와 출력 연동, 작성 내용 유지 |
| 이미지 파일 선택·미리보기·제거 | 통과 |
| 클립보드 이미지 이벤트·개수 초과 | 붙여넣기 경로 동작, 초과 거부, 기존 첨부 유지 |
| 실제 Claude 이미지 질문 | 왼쪽 빨강·오른쪽 파랑을 정확히 인식 |
| 실제 Codex 이미지 질문 | 왼쪽 빨강·오른쪽 파랑을 정확히 인식 |
| 성공한 전송 | 입력과 첨부 초기화, 메타데이터와 응답을 출력에 표시 |
| 화면 재시작·연결 재수립 | 선택·저장 출력 복원, 재연결 중 작성 내용 보존 |
| 1400px·900px | 출력·입력 배치 확인, 가로 넘침 없음 |

검증 기록은 `browser-checks.json`, 화면은 `terminal-1400.png`·`terminal-900.png`, 실제 이벤트는 `run-1795739874102/events.json`에 있다. 화면 검증은 `1683740`에서 수행했으며 이후 토큰 출력 생략·용량 경계·삭제 정리는 자동 검사를 통과했다. 시험 탭·Vite·브리지·데몬은 종료했다.

## 사용자 검토와 제한

- 실제 Tauri 창에서의 수동 검토는 대기 중이다. 사이드바 터미널 또는 에이전트 카드의 터미널 열기로 진입한다. 에이전트 선택 후 하단에서 입력·첨부·전송한다.
- 입력은 새 지시다. 실행 도중 끼워넣기·자동 대기열·CLI 메뉴·Ctrl+C 원시 키 전달은 제공하지 않는다. 중단에는 기존 중지·일시정지 버튼을 사용한다.
- 이미지는 Claude와 Codex app-server에서 지원한다. Codex exec·사용자 정의 명령·Ollama는 텍스트만 제공한다. 선택한 모델 자체가 이미지를 지원하지 않으면 CLI 오류가 표시된다. 실제 시각 검증은 PNG로 수행했다.
- 이미지에는 지시 텍스트를 함께 입력해야 한다. 전송 전 초안·첨부는 화면 메모리에만 있으며, 전체 화면 새로고침이나 앱 종료 후에는 복원하지 않는다. 에이전트 전환과 데몬 재연결 중에는 유지한다.
- 클립보드 검증은 브라우저 ClipboardEvent 경로로 수행했다. 실제 Windows 스크린샷 붙여넣기·한글 IME 조합은 사용자 수동 검토가 필요하다.
- 출력은 구조화된 이벤트의 표시이며 원시 CLI TUI 화면이나 stderr 덤프가 아니다. 기존 인증 정보가 포함될 수 있는 stderr 원문은 계속 노출하지 않는다. 화면 복원은 최근 200개 이벤트, xterm 스크롤백은 5,000줄이다.
- 일시정지 재개 시 첨부 복원은 저장·프로토콜 단위 검사로 확인했다. 실제 이미지 대화 도중의 중단·재개는 별도 수동 검토 대상이다.

참조: [Claude 스트리밍 이미지 입력](https://code.claude.com/docs/en/agent-sdk/streaming-vs-single-mode#send-a-follow-up-with-an-image), [xterm.js FitAddon](https://xtermjs.org/docs/guides/using-addons/). Codex 이미지 입력은 설치 CLI의 `TurnStartParams.json` 스키마와 실제 실행으로 확인했다.

## 수정 파일·라인 (4-5 대비)

| 파일 | 변경 후 라인 | 변경 |
| --- | --- | --- |
| `app/src/pages/TerminalPage.tsx` | 1–37 | 에이전트 선택·초안 보존 |
| `app/src/components/AgentTerminal.tsx` | 1–59 | 저장 출력·실시간 수신·입력·승인·제어 연결 |
| `app/src/components/MessageComposer.tsx` | 1–66 | 여러 줄 입력·붙여넣기·파일·미리보기·전송 |
| `app/src/components/TerminalOutput.tsx` | 1–35 | xterm·크기 조정·출력 추적 |
| `app/src/components/terminalState.ts` | 1–53 | 이벤트 병합·평문 표시·이미지 입력 제한 |
| `app/src/App.tsx` | 4, 11, 22 | 지연 로딩·터미널 경로 |
| `app/src/components/Sidebar.tsx` | 9 | 터미널 메뉴 |
| `app/src/components/AgentCard.tsx` | 7, 71 | 에이전트별 터미널 링크 |
| `app/src/pages/DashboardPage.tsx` | 4, 기존 64행 제거 | 후속 단계 placeholder 제거 |
| `app/src/styles.css` | 321–338 | 터미널·작성창·이미지 배치 |
| `app/package.json`, `app/package-lock.json` | dependencies·lock 항목 | xterm.js·FitAddon |
| `app/tests/terminal-state.test.mjs` | 1–29 | 출력·이미지 경계 검사 |
| `app/src/shared/ImageInput.ts`, `StoredImage.ts`, `TerminalEntry.ts` | 전체 | Rust에서 생성된 타입 |
| `app/src/shared/AgentEventBody.ts`, `Request.ts`, `ResponseBody.ts` | import·이벤트·요청·응답 정의 | 이미지·터미널 통신 타입 생성 |
| `daemon/src/attachments.rs` | 1–208 | 첨부 검증·보관·읽기·삭제·단위 검사 |
| `daemon/src/agents/mod.rs` | 7–11, 33, 189–235, 319, 373–431, 610–616, 685, 865–881, 1052–1097, 1142, 1211 | 텍스트/이미지 실행·재개·삭제 연결 |
| `daemon/src/agents/protocol.rs` | 12–22, 66–80, 220, 234, 245–247, 264–272 | Claude·Codex 이미지 입력 |
| `daemon/src/agents/tests.rs` | 13–137 | 이미지 입력·출력 이력·재개 검사 |
| `daemon/src/repository.rs` | 307–358 | 최근 출력·첨부 참조·실제 상태 조회 |
| `daemon/src/lib.rs` | 첨부 모듈 export | 모듈 등록 |
| `shared/src/agents.rs` | 111–114, 206–232 | 첨부 이벤트·이미지·출력 저장 타입 |
| `shared/src/lib.rs` | 71–78, 190–194 | 메시지 전송·출력 조회 통신 |
| `PLAN.md` | Phase 4-5·4-6 항목 | 사용자 테스트 및 협의 범위 기록 |
| `docs/phase4-6-review.md` | 전체 | 이 검토 기록 |
