// 연동 화면 자리

import Page, { Placeholder } from "../components/Page";

/** 연결된 에이전트 목록이 들어갈 자리 */
export default function IntegrationsPage() {
  return (
    <Page title="연동" description="연결된 에이전트를 관리합니다.">
      <Placeholder phase="Phase 3">연결된 에이전트만 표시(3-8), 고급 설정(역할, 권한, 사용 도구, 작업 폴더)</Placeholder>
    </Page>
  );
}
