// 사용량·한도 화면 자리

import Page, { Placeholder } from "../components/Page";

/** 사용량 요약, 에이전트별 한도 막대, 초기화 일정이 들어갈 자리 */
export default function UsagePage() {
  return (
    <Page title="사용량·한도" description="에이전트별 사용률과 한도 초기화 시각을 봅니다.">
      <Placeholder phase="Phase 6">요약 타일, 에이전트별 한도 막대, 초기화 일정표(6-3)</Placeholder>
    </Page>
  );
}
