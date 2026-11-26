// 에이전트 추가 화면 자리

import Page, { Placeholder } from "../components/Page";

/** 에이전트 고르기 → 자동 확인 → 연결 흐름이 들어갈 자리 */
export default function AddAgentPage() {
  return (
    <Page title="에이전트 추가" description="설치된 CLI를 찾아 버튼 하나로 연결합니다.">
      <Placeholder phase="Phase 3">고르기 → 자동 확인(3-2) → 버튼 하나로 연결(3-8)</Placeholder>
    </Page>
  );
}
