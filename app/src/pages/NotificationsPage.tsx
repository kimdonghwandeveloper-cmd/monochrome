// 알림 화면 자리

import Page, { Placeholder } from "../components/Page";

/** 알림 센터가 들어갈 자리 */
export default function NotificationsPage() {
  return (
    <Page title="알림" description="승인 요청, 입력 대기, 완료, 오류를 모아 봅니다.">
      <Placeholder phase="Phase 7">종류별 필터, 읽음 처리, 승인·답변 바로 하기(7-5)</Placeholder>
    </Page>
  );
}
