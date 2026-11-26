// 화면 공통 틀: 제목, 설명, 본문

import type { ReactNode } from "react";

/** 화면 제목과 한 줄 설명 아래에 본문을 놓는다 */
export default function Page(props: { title: string; description: string; children?: ReactNode }) {
  return (
    <section className="page">
      <header className="page-header">
        <h1>{props.title}</h1>
        <p className="muted">{props.description}</p>
      </header>
      {props.children}
    </section>
  );
}

/** 아직 만들지 않은 기능 자리를 표시한다 (어느 단계에서 만드는지 함께 적는다) */
export function Placeholder(props: { phase: string; children: ReactNode }) {
  return (
    <div className="placeholder">
      <span className="tag">{props.phase}</span>
      <div>{props.children}</div>
    </div>
  );
}
