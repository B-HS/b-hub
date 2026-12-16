# 합의 — 블로그 글 쓰기의 잠금 단위 쓰기(unit of work) 예외 (2026-12-16)

브랜치 `feat/blog-redesign-api`. 블로그 재디자인 API 의 독립 리뷰(계층 관점)에서 "서비스가 트랜잭션 안의 단위 쓰기를 직접 조립하는 것은 `ServiceDb` 메서드 하나가 원자 동작 단위라는 규칙과 어긋나고, 결정 기록이 없다" 는 지적을 받아 남긴다.

## 일반 규칙

- 다중 쓰기의 원자성은 compose 의 `*ServiceDb` 구현 안에서 `db.transaction` 으로 묶고, Service 는 트랜잭션의 존재를 모른다. `*ServiceDb` 메서드 하나가 원자적 도메인 동작 하나다([../architecture.md](../architecture.md) §2 계층 표, 백엔드 컨벤션 §10.3 트랜잭션).

## 예외 — 블로그 글 쓰기(`service/domain/blog/post.ts`)

| 항목 | 내용 |
| --- | --- |
| 범위 | 블로그 글의 쓰기 경로만: `update`(레거시 `PUT /posts/:id`) · `toggleFlag`(SSR 어드민 토글) · `saveDraft` · `discardDraft` · `publish` · `unpublish` 는 `runLockedPostWrite`, `create` 는 `runPostInsert` 를 쓴다. 다른 도메인과 블로그의 다른 쓰기(댓글 · 메시지 · 카테고리 · 태그)는 일반 규칙을 따른다 |
| 형태 | compose 가 트랜잭션을 열고 `posts` 행을 `SELECT … FOR UPDATE` 로 잠근 뒤 `{ post, draft }` 와 트랜잭션에 묶인 `PostWriteStore`(`updatePost` · `replacePostTags` · `insertPostDraft` · `updatePostDraft` · `deletePostDraft` · `findExistingTagIds` · `hasCategory` · `insertPost`)를 서비스 콜백에 넘긴다. 서비스는 그 안에서 revision 비교(409) · 엄격 검증(400) · 발행 시각 결정 · 카테고리 확인(404) · 쓰기 순서를 정한다. 콜백이 던지면 트랜잭션이 롤백된다 |
| 이유 | 409 판정(잠근 행의 revision · 작업본 revision 비교), 잠근 시점의 `now` 로 정하는 상태(초안 · 예약 · 공개)와 그에 따른 쓰기 대상(본행 제자리 · 작업본), 엄격 · 느슨 검증 선택은 도메인 규칙이다. 이것을 쓰기 종류(저장 · 발행 · 발행 취소 · 버리기 · 레거시 수정 · 토글)마다 compose 의 원자 메서드로 만들면 규칙이 compose 로 새거나 여섯 벌로 복제된다. 잠금과 트랜잭션 자체(Drizzle)는 compose 에만 있고 서비스는 Drizzle 을 모르므로 계층 침범은 아니다 |
| 지키는 것 | 서비스는 `PostWriteStore` 의 메서드만 부르고 SQL · `tx` 를 받지 않는다. `updatePost` 는 `revision` 조건부 갱신이라 잠금 밖에서 불려도 409 로 끝난다(방어). 잠근 뒤에 시각(`now`)을 만든다 |
| 정본 | [../domains/blog.md](../domains/blog.md) "게시글 쓰기 경로", 테스트 `tests/service/domain/blog/post.test.ts`(가짜 store 로 전이 · 409 · 검증 순서 · 잠근 뒤의 `now`), `tests/compose/blog.test.ts`(`FOR UPDATE` · 조건부 갱신 SQL) |

같은 패턴을 다른 도메인에 쓰려면 이 문서에 범위를 더하는 결정을 먼저 받는다. 리뷰에서 이 구조를 위반으로 보지 않도록 [../architecture.md](../architecture.md) §2 에서 이 문서로 연결한다.
