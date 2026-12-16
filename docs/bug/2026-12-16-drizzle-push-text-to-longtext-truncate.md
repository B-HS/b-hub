# drizzle-kit push 가 `posts.description` text → longtext 변경을 `truncate table posts` 로 처리하려 함

> 기준: 2026-12-16 (feat/blog-redesign-api) 코드 검증. 다루는 코드: `db/schema.ts`, `drizzle.config.ts`, `scripts/widen-post-description.ts`, `node_modules/drizzle-kit/bin.cjs`(0.31.x)

## 대상 파일

- `db/schema.ts` — `posts.description`(`text` → `longtext`), `post_drafts.description`(신규 `longtext`)
- `scripts/widen-post-description.ts` — 대신 쓴 직접 변경 스크립트
- `package.json` — `db:push` = `drizzle-kit push`

## 증상

- 블로그 재디자인 스키마를 `db:push` 로 반영하려고 `--verbose` 미리 보기를 띄우자, 새 테이블 · 컬럼 · 인덱스 문장과 함께 **`truncate table posts;`** 가 실행 목록에 들어 있었고 데이터 손실 경고("You're about to change description column type from text to longtext with N items")가 떴다.
- 적용 전에 미리 보기에서 발견해 중단했으므로 **데이터는 잃지 않았다**(운영 글 28건 그대로).

## 근본 원인

- drizzle-kit 0.31.x 의 MySQL push 는 `alter_table_alter_column_set_type` 문장을 "데이터 손실 가능 변경" 으로 분류한다. 대상 테이블에 행이 있으면(`select count(*)` > 0) 경고를 모으고 실행 목록에 `truncate table <테이블>;` 을 넣은 뒤 승인을 묻는다(`node_modules/drizzle-kit/bin.cjs` 의 `statement.type === "alter_table_alter_column_set_type"` 분기). text → longtext 처럼 데이터가 그대로 보존되는 확장도 같은 분기로 들어간다.
- 같은 승인 프롬프트가 한 번에 뜨므로, 다른 안전한 변경(새 테이블 · 컬럼 추가)과 함께 승인하면 truncate 도 같이 실행된다.

## 해결

- `posts.description` 확장은 push 에서 분리했다. 사용자 결정(2026-12-16)으로 `scripts/widen-post-description.ts` 를 만들어, 백업 파일을 먼저 쓰고(`--backup-file`, 행 수 검증) `ALTER TABLE posts MODIFY description longtext NOT NULL` 을 직접 실행한 뒤 컬럼 타입 · 글 수 · 본문 문자/바이트 합 · 행별 SHA-256 이 변경 전과 같은지 대조한다. 컬럼 타입이 text · mediumtext 가 아니면 거부하고, 이미 longtext 면 아무것도 하지 않는다(멱등). `--dry-run` 은 현재 타입 · 건수만 출력한다.
- 실행 결과(2026-12-16, 프로덕션): text → longtext, 글 28건 · 본문 100,965자 / 176,101바이트 · 행별 해시 28건 변경 전과 동일. 다시 돌리면 "이미 넓혀져 있음".
- 그 뒤 `db:push` 를 다시 돌려 나머지(`post_drafts` · `site_tools` 생성, `posts.published_at` · `revision` 추가, `categoryId` NULL 허용, FK 2개, 인덱스 2개)만 반영했고, 재실행 시 "No changes detected" 였다.

## 재발 방지

- **컬럼 타입을 바꾸는 `db:push` 는 반드시 `--verbose --strict` 로 먼저 실행해 SQL 문장을 눈으로 확인한다.** 실행 목록에 `truncate table` 이나 `DROP` 이 있으면 승인하지 않고 중단한다. (`bun run db:push --verbose --strict`. `--strict` 는 모든 문장을 실행 전에 승인받게 한다.)
- 데이터가 있는 테이블의 타입 변경(확장 포함)은 push 가 아니라 백업 + 검증이 붙은 직접 변경 스크립트로 한다. 새 테이블 · 컬럼 · 인덱스 추가만 push 로 처리한다.
- 스키마 변경 절차 문서([../guidelines/db-schema-change.md](../guidelines/db-schema-change.md))의 파괴적 변경 절에 같은 규칙을 적었다.
- 스크립트: [../utils/index.md](../utils/index.md) 의 `scripts/widen-post-description.ts`.
