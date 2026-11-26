### 에이전트 규칙

- 코드 작성시에는 함수 마다 어떤 기능을 하는 지 주석을 달  것.
- 코드 검토 전 어느 파일에 어느 라인을 수정했는지 작업 수행 완료 후 답변 시 작성할 것.
- 기능 추가/ 테스트  시 브랜치 생성 하여 main 레포지토리에 영향이 가지 않게 할 것.
- 멋대로 완료되었다고 처리하지 말것.

1. **개발:** develop 워크트리에서 최신 `develop` 기준으로 작업 브랜치를 만든다.
   - `git switch develop && git merge --ff-only main`
   - `git switch -c feature/<기능명>` (문서는 `docs/<이름>`)
   - 작업 단위로 커밋한다. 커밋은 작업 브랜치에서만 한다.
2. **테스트:** test 워크트리에서 작업 브랜치의 커밋을 분리된 HEAD로 체크아웃해 검증한다.  
 (같은 브랜치는 두 워크트리에서 동시에 체크아웃할 수 없으므로 `--detach`를 사용한다.)
   - `git switch --detach feature/<기능명>`
   - `cargo.exe fmt --all -- --check`
   - `cargo.exe clippy --locked --all-targets --all-features -- -D warnings`
   - `cargo.exe test --locked --all-features`
   - 화면(`app/`): `npm ci` 후 `npm run build` (타입 검사 + 빌드). npm 캐시는 `$env:npm_config_cache = 'D:\Monochrome\npm-cache'`로 D 드라이브를 쓴다.
   - 테스트 후 `git status`가 깨끗해야 한다. `cargo test`가 `app/src/shared/`의 TypeScript 타입을 다시 만들기 때문에, 변경이 생기면 생성된 타입이 Rust 타입과 어긋난 것이다.

- 테스트 워크트리에서는 코드를 수정하지 않는다. 실패하면 develop 워크트리에서 고친 뒤 다시 테스트한다.

1. **병합:** 테스트 결과를 보고하고 **사용자 승인을 받은 뒤에만** 메인 리포지토리에서 병합한다.
   - `git merge --no-ff feature/<기능명>`
   - `origin`으로의 push는 사용자가 요청할 때만 한다.
   - 병합 후 develop 워크트리에서 `git switch develop && git merge --ff-only main`으로 동기화하고,  
   병합된 작업 브랜치는 사용자 확인 후 삭제한다.
2. 각 워크트리는 별도의 `target/` 빌드 폴더를 사용하므로 첫 빌드가 오래 걸릴 수 있다.
3. 커밋 메세지는 항상 한글로. (merge, feat, docs 같은 건 영어로 써도 된다)

### 디스크 사용 규칙 (C 드라이브 용량 부족)

C 드라이브는 여유 공간이 적으므로, 빌드·테스트 산출물은 모두 D 드라이브에 둔다.

- 워크트리 위치 (D 드라이브):
  - develop 워크트리: `D:\Monochrome\develop`
  - test 워크트리: `D:\Monochrome\test`
  - 각 워크트리의 `target/`은 워크트리 안에 생기므로 자동으로 D 드라이브를 사용한다.
- 메인 리포지토리(`C:\Users\kimdo\RustroverProjects\Orchestiron`)에서는 원칙적으로 빌드하지 않는다.  
  불가피하게 빌드할 때는 `CARGO_TARGET_DIR`을 D 드라이브로 지정한다.
  - PowerShell: `$env:CARGO_TARGET_DIR = 'D:\Monochrome\target-main'; cargo.exe build`
- 임시 파일, 로그, 스파이크(Phase 1) 프로토타입 등 크기가 커질 수 있는 결과물도 `D:\Monochrome\` 아래에 만든다.
- 이후 프론트엔드(Tauri + React)의 `node_modules/`, Tauri 번들 결과물도 D 드라이브 워크트리 안에서만 생성한다.
- 앱·데몬을 직접 실행할 때는 데이터 폴더를 D 드라이브로 지정한다: `$env:MONOCHROME_HOME = 'D:\Monochrome\data'` (없으면 `%APPDATA%\Monochrome`에 생긴다)
- npm 캐시는 사용자 설정을 바꾸지 않고 명령마다 `$env:npm_config_cache = 'D:\Monochrome\npm-cache'`로 지정한다.
- C 드라이브에 큰 파일을 만들어야 하는 작업이 생기면 진행 전에 사용자에게 먼저 확인한다.
- Rust 툴체인과 의존성 캐시는 D 드라이브에 있다 (사용자 환경변수로 설정됨).
  - `CARGO_HOME = D:\Rust\cargo` (PATH: `D:\Rust\cargo\bin`)
  - `RUSTUP_HOME = D:\Rust\rustup`

