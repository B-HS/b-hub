# blog 도메인

> 기준: 2026-12-16 (feat/blog-redesign-api @ 블로그 재디자인 API — 발행 시각 · 예약 · 작업본 · TOOLS · 댓글/썸네일 공개 필터 반영, 이전 2026-09-07 4차 배치 `bab14e8`) 코드 검증. 다루는 코드: `route/blog/*`, `service/domain/blog/*`, `compose/blog.ts`, `dto/blog/*`, `lib/post-visibility.ts`, `lib/markdown-text.ts`, `lib/markdown-images.ts`, `lib/site-tool-icon.ts`, `lib/site-link-section.ts`, `scripts/backfill-post-published-at.ts`·`seed-site-tools.ts`·`seed-site-profile.ts`·`widen-post-description.ts`, 어드민 `page/admin/pages/blog.tsx`·`tools.tsx`·`page/admin/db.ts`, 썸네일이 쓰는 `service/shared/image-generator.ts`·`font-loader.ts`·`service/shared/cache.ts`, (blog 미배선 공유) `service/shared/markdown.ts`·`image-processor.ts`, `db/schema.ts`, `route/index.ts`, `index.ts`

## 개요

개인 블로그 프론트(`gumyo.net` 서브도메인)가 소비하는 JSON API 도메인. 게시글(post)·카테고리(category)·태그(tag)·댓글(comment)·소셜 피드 메시지(message)·이미지 에셋(image asset)·게시글 OG 썸네일(thumbnail)·사이트 TOOLS(tool)·관리자 JSON 라우트(admin)를 제공한다. 글에는 **발행 시각(`published_at`) 기반 공개 판정**(초안 · 예약 · 공개 · 숨김)과 **임시저장 작업본**(`post_drafts`) · **리비전 충돌 검사**가 있다(아래 [글 상태 모델](#글-상태-모델)). 모든 라우트는 `/api` 하위 `/api/blog/*` 로 마운트된다(`index.ts` 의 `app.route('/api', api)` + `route/index.ts` 의 `/blog/*`). CORS 허용 오리진은 `gumyo.net`·`hyns.dev` 서브도메인이다(`index.ts` `allowedDomains`).

외부 의존은 두 가지다. (1) 이미지 저장소는 Cloudflare R2(S3 호환)이고, 공개 URL은 CDN 도메인 `https://blogimg.gumyo.net`(기본값)로 서빙된다. (2) 이미지 바이너리 수신·webp 변환·R2 업로드는 b-hub 가 아니라 별도 Docker 서비스 `deploy/upload-server` 가 수행하고, 완료 후 `POST /api/blog/images/complete` 콜백으로 b-hub 에 메타데이터만 기록한다(상세: [../deploy.md](../deploy.md)). 마크다운 렌더링 유틸(`service/shared/markdown.ts`)은 이 도메인 코드에 배선되어 있지 않다(아래 [주의사항](#주의사항--함정) 참조).

## 파일 맵

| 파일 | 역할 |
|------|------|
| `dto/blog/post.ts` | 게시글 목록 쿼리(`view`·`tagIds`·`tagMatch`·`status`)·피드 쿼리·생성/수정/임시저장/발행/발행 취소 요청·응답 Zod 스키마, `PostListQuery`·`PostCreateInput`·`PostUpdateInput`·`PostContentInput` 등. 상수 `POST_TITLE_MAX_LENGTH`(255)·`POST_DESCRIPTION_MAX_LENGTH`(300,000)·`POST_TAG_IDS_MAX_COUNT`(50) |
| `dto/blog/comment.ts` | 댓글 목록 쿼리/생성/수정/응답 스키마 |
| `dto/blog/category.ts` | 카테고리 생성/응답 스키마 |
| `dto/blog/tag.ts` | 태그 생성/응답 스키마 |
| `dto/blog/message.ts` | 메시지 목록 쿼리/생성/응답·사용자 프로필 응답 스키마 |
| `dto/blog/image.ts` | 이미지 업로드 prepare/complete 요청·응답, 목록 응답 스키마 |
| `dto/blog/tool.ts` | TOOLS 응답 스키마 `siteToolResponseSchema`(`href` 는 https URL, `icon` 은 `SITE_TOOL_ICONS` 22종 `z.enum`) |
| `dto/blog/site-link.ts` | 사이트 링크 공개 · 관리자 응답 스키마(`siteLinkResponseSchemas` · `adminSiteLinkResponseSchemas`, 구역별로 about 만 `mailto:` 허용)와 전체 저장 요청 `siteLinkReplaceSchema`(label trim 1 ~ 100자, href 500자, 구역마다 30개) |

> `dto/blog/*` 의 응답 스키마(`postResponseSchema` · `categoryResponseSchema` · `commentResponseSchema` · `messageResponseSchema` 등)는 `describeRoute` 의 `resolver` 에 연결돼 있지 않아 OpenAPI(`/docs`)에 나오지 않는다. 응답 모양의 참조 정의이고, 런타임에서는 `siteToolResponseSchema`(TOOLS 행 검증)만 쓰이며 나머지는 운영 점검 스크립트 `docs/utils/check-blog-read-paths.ts` 가 응답을 검증할 때 쓴다.
| `route/blog/post.ts` | 게시글 목록/피드/상세/생성/수정/임시저장/작업본 버리기/발행/발행 취소 라우트 (`createPostRoute`) |
| `route/blog/thumbnail.ts` | 게시글 OG PNG 썸네일 생성 라우트 (`createThumbnailRoute`) |
| `route/blog/comment.ts` | 댓글 목록/작성/수정/삭제 라우트 (`createCommentRoute`) |
| `route/blog/category.ts` | 카테고리 목록/생성 라우트 (`createCategoryRoute`) |
| `route/blog/tag.ts` | 태그 목록/생성 라우트 (`createTagRoute`) |
| `route/blog/message.ts` | 메시지 피드/프로필/작성/삭제 라우트 (`createMessageRoute`) |
| `route/blog/tool.ts` | TOOLS 공개 목록 라우트 (`createToolRoute`, 세션 안 읽음) |
| `route/blog/site-link.ts` | 사이트 링크(소개 · TOOLS) 공개 목록 라우트 (`createSiteLinkRoute`, 세션 안 읽음). 관리자 조회 · 저장은 `route/blog/admin.ts` 의 `/site-links` |
| `route/blog/site-settings.ts` | 사이트 설정(프로필 · 소개 · TOOLS) 공개 조회 라우트 (`createSiteSettingsRoute`, 세션 안 읽음). 관리자 조회 · 통합 저장은 `route/blog/admin.ts` 의 `/site-settings` |
| `route/blog/image.ts` | 이미지 목록/prepare/삭제/complete 라우트 (`createImageRoute`) |
| `route/blog/admin.ts` | 관리자 JSON 라우트: 사용자/게시글(목록·상태별 개수·편집 조회)/댓글 조회·삭제·숨김 (`createAdminRoute`) |
| `service/domain/blog/post.ts` | 게시글 서비스: list/getById(공개 글만 views++)/getByIdWithoutView/listFeed/countByStatus/getEditorState + 쓰기(create/update/toggleFlag/saveDraft/discardDraft/publish/unpublish/delete). 의존성 `{ db, now, imagePublicBaseUrl }` (`createPostService`). 행 타입은 `db/schema` 의 `Post` · `PostDraft` 에서 `Pick`/`Omit` 으로 유도한다 |
| `service/domain/blog/comment.ts` | 댓글 서비스: 글 공개 판정 + 비밀 댓글 마스킹 + 작성자 소유 검증 + admin 삭제/숨김. 의존성 `{ db, now }` (`createCommentService`) |
| `service/domain/blog/message.ts` | 메시지 서비스: 피드/프로필/작성/소프트삭제 (`createMessageService`) |
| `service/domain/blog/tool.ts` | TOOLS 서비스: 숨김 제외 행을 DTO 로 검증해 통과한 것만 반환 (`createToolService`) |
| `service/domain/blog/site-link.ts` | 사이트 링크 서비스: 공개 목록 · 관리자 조회(`version` 해시) · 전체 저장(`replaceAll`, 잠금 쓰기) (`createSiteLinkService`, `createSiteLinkVersion`) |
| `service/domain/blog/blog-image.ts` | 이미지 에셋 서비스: HMAC 업로드 토큰 발급/검증, prepare/complete/list/delete (`createBlogImageService`) |
| `compose/blog.ts` | 위 서비스의 `*ServiceDb` 를 Drizzle 로 인라인 구현·주입(+ `toolService.db`) + `categoryDb`/`tagDb`/`adminDb` (`composeBlog`). 쓰기는 `runLockedPostWrite`(`posts` `FOR UPDATE` 트랜잭션) · `runLockedSiteLinkWrite`(`site_tools` 전체 `FOR UPDATE` 트랜잭션) · `runLockedSiteSettingsWrite`(`site_profile` 행 → `site_tools` 전체 순서로 `FOR UPDATE` 트랜잭션) |
| `lib/post-visibility.ts` | **공개 판정의 단일 구현** — 상태 파생 · 공개/상태별 SQL 조건 · `published_at` 결정 규칙 · 리비전 문자열. 상세 [../reference/lib-utilities.md](../reference/lib-utilities.md) |
| `lib/markdown-text.ts`·`lib/markdown-images.ts`·`lib/site-tool-icon.ts`·`lib/site-link-section.ts` | 발췌/읽는 시간, 본문 이미지 URL → R2 키, 사이트 링크 아이콘 허용 목록(22종), 사이트 링크 구역 `SITE_LINK_SECTIONS = ['about', 'tools']` |
| `scripts/backfill-post-published-at.ts`·`seed-site-tools.ts`·`seed-site-profile.ts`·`widen-post-description.ts` | 운영 반영 보조 스크립트(아래 [운영 반영 절차](#운영-반영-절차)) |
| `page/admin/pages/blog.tsx`·`tools.tsx`, `page/admin/db.ts` | SSR 어드민(Posts 상태 필터 · 발행 토글, TOOLS 관리). 글 플래그 토글(발행 · 숨김 · 공지 · 댓글 허용)은 주입받은 `postService.toggleFlag` 를 부른다. [../admin-features.md](../admin-features.md) |
| `compose/types.ts` | `ComposeBlogArgs`(= core + `storageService` + `imageProcessor`) |
| `service/shared/image-generator.ts` | satori→resvg(WASM)로 PNG 생성(공유). **썸네일 라우트가 사용**(`route/index.ts` 가 `imageGenerator` 주입). 상세 [../reference/shared-services.md](../reference/shared-services.md) |
| `service/shared/font-loader.ts` | 폰트 로드(공유). 썸네일이 `Noto Sans KR` 400/700 로드에 사용. 상세 [../reference/shared-services.md](../reference/shared-services.md) |
| `service/shared/markdown.ts` | 마크다운→HTML 변환·HTML sanitize·strip/truncate 유틸 (공유). **현재 blog 런타임 미배선** |
| `service/shared/image-processor.ts` | sharp 래퍼 toWebp/toPng/resize/getMetadata(10MB 상한, 공유). blog 런타임에서 직접 호출 안 함(→ upload-server) |
| `route/index.ts` | `/blog/*` 마운트(아래 [엔드포인트](#api-엔드포인트)) |
| `tests/dto/blog/*`, `tests/route/blog/*`, `tests/service/domain/blog/*`, `tests/compose/blog.test.ts`, `tests/scripts/*` | 도메인 테스트(아래 [테스트](#테스트)) |

## 데이터 모델

`db/schema.ts` 의 블로그 관련 테이블(물리 테이블명). 컬럼 상세·전체 스키마는 [../reference/db-schema.md](../reference/db-schema.md) 참조.

| 테이블(물리명) | 핵심 컬럼 | 관계 |
|------|------|------|
| `posts` | `postId`(PK, auto), `categoryId`(FK, **NULL 허용**), `title`, `description`(**longtext**), `views`, `isPublished`/`isHide`/`isNotice`/`isComment`, `published_at`(datetime NULL, **공개 시각**), `revision`(int, 기본 0, **저장 충돌 검사용**), `created_at`/`updated_at`(datetime) | `categoryId`→`categories.categoryId` |
| `post_drafts` | `post_id`(PK), `title`, `description`(longtext), `category_id`(NULL 허용), `tag_ids`(json `number[]`, NULL 허용), `is_notice`/`is_hide`/`is_comment`, `revision`(기본 1), `base_revision`, `saved_at`, `created_at` | `post_id`→`posts`(cascade), `category_id`→`categories`(set null) |
| `site_tools` | `id`(PK), `slug`(unique), `section`(`about` · `tools`, 기본 `tools`), `label`, `href`, `icon`, `sort_order`, `is_hide`, `created_at`/`updated_at` | — |
| `site_profile` | `id`(PK, 자동 증가 아님, 항상 1 — 행 하나뿐), `name`, `handle`, `role_label`, `tagline`, `log_bio`, `started_on`(date NULL, 문자열 `YYYY-MM-DD`), `location`, `created_at`/`updated_at` | — |
| `categories` | `categoryId`(PK), `category`, `isHide` | — |
| `tags` | `tagId`(PK), `tag` | — |
| `post_tags` | `postId`, `tagId`, `unique(postId, tagId)` | `postId`→`posts`(cascade), `tagId`→`tags`(cascade) |
| `comments` | `commentId`(PK), `postId`(FK), `userId`(FK), `comment`(text), `isHide`, `created_at`/`updated_at` | `postId`→`posts`, `userId`→`user`(cascade) |
| `image_assets` | `id`(PK, uuid varchar36), `r2_key`(unique), `bucket`, `mime_type`, `size_bytes`, `width`/`height`, `checksum`, `uploaded_by`(FK) | `uploaded_by`→`user`(set null) |
| `messages` | `id`(PK, uuid), `userId`(FK), `body`(text), `replyToId`, `retweetOfId`, `created_at`/`updated_at`, `deleted_at`(소프트삭제) | `userId`→`user`(cascade) |
| `message_images` | `messageId`, `imageId`, `order`, `unique(messageId, imageId)` | `messageId`→`messages`(cascade), `imageId`→`image_assets`(cascade) |
| `follows` | `followerId`, `followingId`, `unique` | 프로필 팔로워/팔로잉 카운트 산출용 |
| `user` | `id`, `name`, `email`, `image`, `role` | 댓글/메시지 작성자·admin 판정(`role === 'admin'`)에 조인 |

### 글 상태 모델

상태는 저장된 컬럼이 아니라 `isPublished` · `published_at` · `isHide` 와 요청 시각 `now` 에서 **파생**한다(`lib/post-visibility.ts`). 공개 판정의 구현은 이 파일 한 곳이고, 서비스 · compose · 어드민이 모두 여기서 가져다 쓴다.

| 상태 | 조건 | 비admin 에게 |
|------|------|--------------|
| `draft` 초안 | `isPublished = 0` | 안 보임 |
| `scheduled` 예약 | `isPublished = 1` 이고 `published_at > now`(또는 `published_at` 이 NULL — fail-closed. 상태 필터 · 개수의 `scheduled` 도 NULL 을 포함해 표시와 같다) | 안 보임 |
| `published` 공개 | `isPublished = 1` 이고 `published_at <= now`(경계 포함) | `isHide = 0` 일 때만 보임 |
| 숨김 | 상태가 아니라 플래그. `isPublished = 1 AND isHide = 1` | 안 보임 |

- **공개 = `isPublished = 1 AND isHide = 0 AND published_at <= now`**. 목록 · 상세 · 이웃 · 피드 · 댓글 · 썸네일 · 카테고리/태그 글 수가 전부 이 조건을 쓴다. 지점마다 요청당 `now` 를 한 번만 만들어 SQL 과 JS 판정이 같은 시각을 쓴다.
- **작업본(`post_drafts`)** 은 공개본(`isPublished = 1`)이 있는 글에만 존재한다. 공개 글을 임시저장하면 공개본은 그대로 두고 작업본에만 쓰고, 초안 · 예약 글의 임시저장은 본행을 제자리에서 고친다. `revising` 상태 필터 = 작업본이 있는 글.
- **리비전**: `"{posts.revision}.{post_drafts.revision ?? 0}"` 형식의 불투명 문자열(예: `3.2`). 클라이언트는 편집 조회(`GET /admin/posts/:id`)에서 받은 값을 저장 요청에 그대로 싣고, 쓰기 응답이 주는 새 값을 다음 요청에 쓴다. 서버는 `posts` 행을 `FOR UPDATE` 로 잠근 뒤 문자열을 그대로 비교해 다르면(그리고 `force` 가 아니면) 409 `BLOG_POST_CONFLICT` 로 아무것도 쓰지 않는다. 본행에 쓰는 모든 전이는 `posts.revision` 을 +1 하고(작업본을 버릴 때도), 작업본 저장은 작업본 번호만 +1 한다. 새 글은 `"0.0"` 이다.
- **`published_at` 규칙**: 발행하면 입력 시각(없으면 기존 값이 `now` 이하일 때 그대로, 아니면 `now`), 발행 취소하면 미래 값(예약)은 NULL 로 비우고 과거 값은 첫 공개 시각으로 보존한다. 허용 범위는 2000-01-01T00:00Z ~ `now + 366일`(밖이면 400), 이미 공개된 글에 미래 시각을 주면 400. 값은 초 단위로 내려 저장한다(`datetime` 이 fsp 없이 반올림하므로).

- 레거시 `images` 테이블(`imageId` PK, `fileName`/`url` 등)은 스키마에 존재하나 blog 라우트/서비스/compose 어디서도 참조되지 않는다(grep 확인). 현재 이미지 파이프라인은 `image_assets` 만 쓴다.
- `message_likes`·`message_bookmarks` 테이블도 스키마에 있으나 현재 blog 라우트/서비스에 배선되어 있지 않다(메시지 응답에 좋아요/북마크 수 없음).

## API 엔드포인트

경로는 `index.ts`(`/api` 마운트) + `route/index.ts`(`/blog/*` 마운트) + 각 라우트 파일 기준. 인증은 핸들러 내부 `getSession` 으로 걸린다(전역 인증 미들웨어 없음). "admin" = 세션 존재 + `user.role === 'admin'`.

### 게시글 (`route/blog/post.ts`, `route/blog/thumbnail.ts` — 둘 다 `/blog/posts` 에 마운트)

| Method | Path | 인증 | 설명 |
|--------|------|------|------|
| GET | `/api/blog/posts` | 없음(admin 세션이면 필터 해제) | 게시글 목록. `paginatedResponse`. 쿼리: `page`/`limit`(≤100)/`view`(`full`·`summary`, 기본 `full`)/`keyword`(trim 뒤 ≤100자)/`categoryId`/`tagId`/`tagIds`(콤마 문자열 또는 반복 파라미터, ≤10개)/`tagMatch`(`any`·`all`)/`isNotice`/`status`/`isPublished`/`isHide`. **비admin 은 서버가 공개 글만으로 좁히고 `status`·`isPublished`·`isHide` 를 무시**한다(서비스가 `publicOnly` 로 판정, 라우트는 쿼리를 그대로 넘긴다). 잘못된 `status` 값은 400 |
| GET | `/api/blog/posts/feed` | 없음(세션 안 읽음) | 공개 글 경량 피드 `{ posts }`(사이트맵 · RSS 용, `limit` 1 ~ 5000 기본 5000). `/:id` 보다 먼저 등록 |
| GET | `/api/blog/posts/:id` | 없음(admin 세션이면 비공개도 조회) | 게시글 상세 `{ post, prev, next }`. **비admin 이 공개가 아닌 글(초안 · 예약 · 숨김)을 요청하면 `BLOG_POST_NOT_FOUND`(404)**. 조회수는 공개 글일 때만 +1 |
| GET | `/api/blog/posts/:id/thumbnail` | 없음 | 1200×630 OG PNG 생성(satori+resvg, Noto Sans KR). **공개 글만**(쿠키를 보지 않으므로 admin 도 같다): 초안 · 예약 · 숨김 · 없는 글 · 숫자 아닌 id 는 렌더하지 않고 404 JSON. `Cache-Control: public, max-age=3600`(발행 취소 · 숨김 뒤 받아 간 쪽에 오래 남지 않게 1시간, 예전 30일 `immutable`). 조회수를 올리지 않는다. 렌더 결과는 프로세스 내 LRU 캐시(20건·1시간)에 담긴다(아래 [썸네일](#썸네일-og-이미지)) |
| POST | `/api/blog/posts` | admin | 게시글 생성. 기본 초안, `isPublished:true` 면 발행(`publishedAt` 이 미래면 예약). 응답 `{ postId, status, publishedAt, revision }` |
| PUT | `/api/blog/posts/:id` | admin | **레거시 수정 · 플래그 변경**. 본행에 직접 쓴다(`tagIds` 전달 시 재설정, 최대 50개). `revision` 이 있을 때만 충돌 검사(`force` 없음). 응답 `{ postId, status, publishedAt, revision }` |
| PUT | `/api/blog/posts/:id/draft` | admin | 임시저장. 요청 `PostContentInput & { revision, force? }`. 초안 · 예약 글이면 본행을 제자리 저장(`target: 'post'`), 공개 글이면 작업본에만 저장(`target: 'draft'`). **예약 글은 엄격 검증**(제목 · 본문 · 카테고리 중 하나라도 비면 400, 아무것도 쓰지 않음). 응답 `{ postId, target, revision, savedAt }` |
| DELETE | `/api/blog/posts/:id/draft` | admin | 작업본 버리기(본문 없음, 멱등). 응답 `{ postId, discarded, revision }` |
| POST | `/api/blog/posts/:id/publish` | admin | 발행 · 예약 · 예약 시각 변경 · 지금 발행 · 변경 발행. 요청 `{ content, publishedAt?, revision, force? }`. 응답 `{ postId, status, publishedAt, revision }` |
| POST | `/api/blog/posts/:id/unpublish` | admin | 발행 취소 · 예약 취소. 요청 `{ content, revision, force? }`. 응답 `{ postId, status: 'draft', revision }` |

### 댓글 (`route/blog/comment.ts` — `/blog/comments`)

| Method | Path | 인증 | 설명 |
|--------|------|------|------|
| GET | `/api/blog/comments?postId=` | 없음(세션을 읽음) | 게시글별 댓글 목록 `{ comments }`. **비admin(손님 포함)은 글이 없거나 공개가 아니면 404 `BLOG_POST_NOT_FOUND`**(전에는 없는 글에 200 `[]`). admin 은 글 상태를 보지 않고 항상 200. 비밀 댓글(`isHide`)의 `comment` 는 작성자 본인과 admin 에게만 원문, 그 밖은 `''` |
| POST | `/api/blog/comments` | 로그인 | 댓글 작성(role 무관, 로그인만). 검사 순서: 세션 없음 401 → 글이 없거나 (비admin 이면) 공개가 아님 404 `BLOG_POST_NOT_FOUND` → `posts.isComment=false` 403 `FORBIDDEN`. 공개가 아닌 글은 댓글이 닫혀 있어도 비admin 에게 403 이 아니라 404(존재를 알리지 않음). admin 은 공개가 아닌 글에도 쓸 수 있다 |
| PATCH | `/api/blog/comments/:id` | 로그인 + 작성자 | 댓글 수정(소유자가 아니거나, 비admin 인데 글이 공개가 아니면 `BLOG_COMMENT_NOT_FOUND`). 응답 `{ success: true, postId }` |
| DELETE | `/api/blog/comments/:id` | 로그인 + 작성자 | 댓글 삭제(수정과 같은 404 조건). 응답 `{ success: true, postId }` |

### 카테고리 / 태그 (`route/blog/category.ts`·`tag.ts`)

| Method | Path | 인증 | 설명 |
|--------|------|------|------|
| GET | `/api/blog/categories` | 없음 | 노출 카테고리 목록(`isHide = false` 만) `{ categories: { categoryId, category, isHide, postCount }[] }`. `postCount` = **공개 글 수**(글 수 0 인 카테고리도 나온다) |
| POST | `/api/blog/categories` | admin | 카테고리 생성. 응답 `{ categoryId, category, isHide }`(`postCount` 없음) |
| GET | `/api/blog/tags` | 없음(세션을 읽음) | 태그 목록 `{ tags: { tagId, tag, postCount }[] }`. `postCount` = 공개 글 수. **비admin(손님 포함)은 공개 글이 하나 이상 붙은 태그만**(예약 · 초안에만 쓰인 태그 이름을 숨김), admin 은 `postCount` 0 인 태그까지 전부(에디터 태그 선택용). 응답이 쿠키에 따라 다르므로 bblog 의 공개 렌더는 쿠키 없이, 에디터는 admin 쿠키를 실어 부른다 |
| POST | `/api/blog/tags` | admin | 태그 생성. 응답 `{ tagId, tag }` |

### TOOLS (`route/blog/tool.ts` — `/blog/tools`)

| Method | Path | 인증 | 설명 |
|--------|------|------|------|
| GET | `/api/blog/tools` | 없음(세션 안 읽음) | 사이트 TOOLS 공개 목록 `{ tools: { id, slug, label, href, icon, sortOrder }[] }`. `section = 'tools'` · `is_hide = false` 만, `sort_order` · `id` 오름차순. 행마다 DTO(`href` https URL, `icon` 허용 목록 22종)를 통과한 것만 싣고, 통과 못 한 행은 빼서 응답 전체는 성공한다(없으면 `[]`). DB 오류 500, 서비스 배선이 없으면 503 `SERVICE_NOT_CONFIGURED` |
| GET | `/api/blog/site-settings` | 없음(세션 안 읽음) | 사이트 설정 공개 조회 `{ profile: SiteProfile \| null; about: SiteLink[]; tools: SiteLink[] }`(`route/blog/site-settings.ts`). 링크는 `/site-links` 와 같은 규칙. 관리자 조회 · 저장은 `/api/blog/admin/site-settings` |
| GET | `/api/blog/site-links` | 없음(세션 안 읽음) | 사이트 링크 공개 목록 `{ about: SiteLink[]; tools: SiteLink[] }`(`route/blog/site-link.ts`). 숨김 제외, 구역마다 `sort_order` · `id` 오름차순, DTO 를 통과한 행만(about 은 `mailto:` 도). 관리자 조회 · 저장은 `/api/blog/admin/site-links` |

### 메시지 (소셜 피드) (`route/blog/message.ts` — `/blog/messages`)

| Method | Path | 인증 | 설명 |
|--------|------|------|------|
| GET | `/api/blog/messages/user/:userId` | 없음 | 사용자별 메시지 피드(`page`/`size`, 소프트삭제 제외, 이미지 포함). 이미지는 **작성 순서**(`POST /messages` 의 `imageIds` 순서) |
| GET | `/api/blog/messages/user/:userId/profile` | 없음 | 사용자 프로필 `{ id, name, image, followersCount, followingCount }`(**`email` 제거** — 2026-12-16, compose 가 SELECT 하지 않고 서비스 타입에도 없다. 새 bblog 는 이 엔드포인트를 쓰지 않는다). 없으면 `NOT_FOUND` |
| POST | `/api/blog/messages` | admin | 메시지 작성(`imageIds` 순서대로 연결). `imageIds` 는 **UUID 형식만** 허용(`z.uuid()`) |
| DELETE | `/api/blog/messages/:id` | admin + 작성자 | 메시지 소프트 삭제(`deleted_at` 설정) |

### 이미지 (`route/blog/image.ts` — `/blog/images`)

| Method | Path | 인증 | 설명 |
|--------|------|------|------|
| GET | `/api/blog/images` | admin | 이미지 목록(메시지에 미사용된 에셋만) |
| POST | `/api/blog/images/prepare` | admin | 업로드 준비: `assetId`·`s3Key`(`<assetId>.webp`)·HMAC `uploadToken`·`uploadUrl`·`expiresAt` 발급 |
| DELETE | `/api/blog/images/:id` | admin | 이미지 삭제(R2 오브젝트 + DB 로우) |
| POST | `/api/blog/images/complete` | uploadToken(HMAC) | 업로드 완료 콜백. **세션 없이 토큰 검증**(`deploy/upload-server` 가 호출) |

### 관리자 JSON (`route/blog/admin.ts` — `/blog/admin`)

| Method | Path | 인증 | 설명 |
|--------|------|------|------|
| GET | `/api/blog/admin/users` | admin | 전체 사용자(+댓글 수) |
| DELETE | `/api/blog/admin/users/:id` | admin | 사용자 삭제 |
| GET | `/api/blog/admin/posts` | admin | 전체 게시글(카테고리 조인). 행마다 `publishedAt`·`hasDraft`·`status` 추가 |
| GET | `/api/blog/admin/posts/counts` | admin | 상태별 글 수 `{ published, scheduled, draft, hidden, revising }`. `/posts/:id` 보다 먼저 등록 |
| GET | `/api/blog/admin/posts/:id` | admin | 편집 화면용 `{ post, draft, revision }`(조회수 미증가). `draft` 는 작업본 또는 null(`tagIds` NULL 은 `[]`, `isStale = baseRevision !== posts.revision`) |
| DELETE | `/api/blog/admin/posts/:id` | admin | 게시글 삭제(작업본은 FK cascade) |
| PATCH | `/api/blog/admin/posts/:id` | admin | 게시글 숨김 토글(`isHide`). `PUT /posts/:id` 와 같은 서비스 · 같은 규칙 |
| GET | `/api/blog/admin/comments` | admin | 전체 댓글(게시글 제목 조인) |
| DELETE | `/api/blog/admin/comments/:id` | admin | 댓글 삭제. 응답 `{ commentId, postId }` |
| PATCH | `/api/blog/admin/comments/:id` | admin | 댓글 숨김 토글(`isHide`). 응답 `{ commentId, isHide, postId }` |
| GET | `/api/blog/admin/site-links` | admin | 사이트 링크 편집용 `{ about, tools, version }`(숨김 포함, 항목마다 `isHide`) |
| PUT | `/api/blog/admin/site-links` | admin | 두 구역 전체 저장 `{ version, about, tools }`(아래 [사이트 링크](#사이트-링크-소개--tools)). 응답은 GET 과 같은 모양 |
| GET | `/api/blog/admin/site-settings` | admin | 사이트 설정 편집용 `{ version, profile, about, tools }`(링크는 숨김 포함) |
| PUT | `/api/blog/admin/site-settings` | admin | 프로필 + 두 구역 링크 통합 저장 `{ version, profile, about, tools }`(아래 [사이트 설정](#사이트-설정-프로필--소개--tools)). 응답은 GET 과 같은 모양 |

> 이 JSON 라우트는 SSR 어드민 콘솔(`/admin/blog`, `page/admin/pages/blog.tsx`)과 별개다. SSR 어드민 UI는 [../admin-features.md](../admin-features.md) 참조.

## 핵심 흐름

### 게시글 목록/상세(읽기 경로)
- `createPostRoute` → 먼저 `deps.getSession(c)` 로 admin 여부를 판정하고, 쿼리는 그대로 두고 `publicOnly: !isAdmin` 으로 `postService.list()` 를 호출한다. 비admin 의 `isPublished`·`isHide`·`status` 를 무시하는 정책은 서비스 한 곳(`resolveListVisibility`)에 있다. 서비스가 요청당 `now` 를 한 번 만들어 `getPostList` 에 넘기고, `compose/blog.ts` 가 `categories` 를 left join 해 동적 조건을 만든다.
    - **가시성 조건**: 비admin = `createPublicPostCondition(now)`. admin 은 `status` 가 있으면 `createPostStatusCondition(status, now)`, 없으면 레거시 불리언(아래).
    - **레거시 불리언(admin, `status` 없음)**: `isPublished=true` 는 `isPublished = 1 AND published_at <= now`(**admin 에게도 발행 시각이 지난 글만**. 예약 글과 `published_at` 이 NULL 인 행이 빠진다), `isPublished=false` 는 `isPublished = 0`(초안만), `isHide` 는 그대로 `eq`. `status` 가 있으면 레거시 불리언은 무시한다. 옛 bblog 가 admin 쿠키로 `isPublished=true&isHide=false` 목록을 불러도 예약 글이 섞이지 않게 하려는 결정이다(계획 4.3 의 "컬럼 비교만" 에서 바꿈).
    - **정렬**: 기본 `published_at DESC, postId DESC`(예전 `created_at DESC`). admin 의 `status=draft` 는 `updated_at DESC, postId DESC`, `status=revising` 은 작업본 `saved_at DESC, postId DESC`.
    - **검색 범위**: `keyword` 는 제목 · 본문 · **태그 이름**의 `LIKE`(와일드카드는 `escapeLikePattern` 으로 이스케이프, 태그는 `EXISTS` 서브쿼리)다. 예전에는 제목만 검색했다. 상한 100자(trim 뒤)이고 공백만 있으면 400 이 아니라 조건 없음으로 처리한다.
    - **태그 필터**: `tagId` 와 `tagIds` 를 합쳐 `tagMatch=any`(하나라도, `EXISTS`)·`all`(전부, `COUNT(DISTINCT tagId) = 개수`).
    - 응답 항목에는 기존 키 뒤에 `publishedAt`·`status`(`derivePostStatus`)·`excerpt`(200자)·`readingMinutes`·`commentCount`·`hasDraft`(admin 만 실제 값, 비admin 은 항상 false)가 붙는다. `view=summary` 는 `description` 을 뺀다. `categoryId`·`categoryName` 은 초안에서 null 일 수 있다.
- **태그는 상관 서브쿼리로 뽑는다**: `createPostTagsJsonExpression()`(`compose/blog.ts` 상단)이 select 목록 안에서 `(SELECT COALESCE(JSON_ARRAYAGG(JSON_OBJECT('tagId', …, 'tag', …)), JSON_ARRAY()) FROM post_tags LEFT JOIN tags … WHERE post_tags.postId = posts.postId)` 를 만든다. 목록·상세가 같은 표현식을 쓰므로 `tags` 필드 모양(빈 배열 포함)은 같다. `commentCount`(댓글 수 서브쿼리)와 `hasDraft`(`EXISTS`)도 같은 방식이다.
- **목록과 total 은 병렬 실행**한다: 정렬·페이지네이션이 붙은 목록 쿼리와 `COUNT(*)` 쿼리를 `Promise.all` 로 함께 던진다(같은 조건 배열을 공유).
- 상세: `postService.getById(id, { publicOnly: session?.user.role !== 'admin' })`(id 는 다른 경로와 같은 `parsePostId` 로 파싱). `publicOnly` 는 **필수 인자**다 — 빠뜨리면 타입 오류이고, 비공개 글을 주는 호출은 `publicOnly: false` 를 명시해야 한다(fail-closed). 서비스는 행을 읽고 `isPublicPost(row, now)` 로 판정해 `publicOnly` 인데 공개가 아니면 `null`(→ 라우트가 `BLOG_POST_NOT_FOUND` throw)을 돌려준다. **조회수는 공개 글일 때만 +1** 한다(admin 이 초안 · 예약 글을 미리 봐도 오르지 않는다. 전에는 admin 이 열면 항상 올랐다). 이웃(`prev`/`next`, 공개 글 중 `published_at` 기준 앞뒤 1건)도 현재 글이 공개일 때만 찾는다. 응답 `post` 는 목록 항목 + `images: { url, width, height }[]`(본문에서 뽑은 이미지 URL 을 `image_assets.r2_key` 와 대조, 크기를 모르는 이미지는 뺀다)다.
- 조회수 없는 읽기: `postService.getByIdWithoutView(id, { publicOnly })` 는 `getPostById` 만 호출한다(`publicOnly` 필수, 참이면 `isPublicPost` 가 아닐 때 `null`). 썸네일 라우트가 `publicOnly: true` 로 쓴다.
- `getById` 의 `shouldCountView`(기본 true)는 운영 DB 읽기 전용 점검 스크립트(`docs/utils/check-blog-read-paths.ts`)가 조회수 UPDATE 없이 상세 경로를 확인하려고 `false` 로 넘기는 용도다. 라우트는 쓰지 않는다.
- 피드: `postService.listFeed({ limit })` — 공개 글만, `description` 앞 4000자(`FEED_DESCRIPTION_HEAD_LENGTH`)에서 만든 `excerpt`. 4000자 경계에서 코드 펜스가 닫히지 않으면 펜스 내용이 요약에 섞일 수 있다(테스트 부채).
- 편집 조회: `postService.getEditorState(id)` → `{ post, draft, revision }`, 조회수를 올리지 않는다.

### 게시글 쓰기 경로(admin 전용)
- 모든 쓰기는 `compose` 의 `runLockedPostWrite` — 한 트랜잭션에서 `posts` 행을 `FOR UPDATE` 로 잠그고 `post_drafts` 를 읽은 뒤(작업본 읽기는 잠그지 않는다 — 다른 글 두 개에 동시에 첫 작업본을 만들 때의 gap lock 교착을 피하려는 선택) 서비스의 쓰기 로직을 실행한다. 순서: 잠금 → revision 비교(409) → 엄격 검증(400) → 발행 시각(400) → 카테고리 존재(404) → 쓰기. 서비스는 **잠금을 잡은 뒤(콜백 안에서)** `now` 를 한 번 만들고 초 단위로 내려, 상태 판정 · "아직 공개 전" 가드 · `published_at` · `updated_at` 을 모두 그 값으로 정한다(잠금을 기다리는 사이 예약 시각이 지나도 공개본을 제자리에서 덮지 않는다). 서비스가 `PostWriteStore` 의 단위 쓰기를 직접 조립하는 이 구조는 계층 규칙의 예외로 합의돼 있다([../acknowledge/2026-12-16-blog-locked-post-write.md](../acknowledge/2026-12-16-blog-locked-post-write.md)).
- **검증 두 모드**: _느슨함_(초안 생성 · 초안과 공개 글의 임시저장 · 발행 취소) — `title` 0~255자, `description` 0~300,000자, `categoryId` 양의 정수 또는 null, `tagIds` 양의 정수 배열 최대 50개. _엄격함_(발행 · 예약, `isPublished:true` 생성, 결과가 발행 상태인 `PUT /posts/:id`, **예약 글의 임시저장**) — 위에 더해 trim 뒤 제목 · 본문 1자 이상, `categoryId` 필수. 예약 글은 시각이 되면 그대로 공개되므로 제자리 저장도 발행과 같은 규칙을 쓴다(빈 글이 자동 공개되는 것을 막음). 어기면 400 `VALIDATION_ERROR`. 두 모드 공통으로 null 이 아닌 `categoryId` 가 없는 카테고리면 404 `BLOG_CATEGORY_NOT_FOUND`, 없는 태그 id 와 중복 id 는 조용히 뺀다(본행 태그와 작업본 `tag_ids` 모두).
#### 쓰기 전이 요약

| 요청 | 대상 상태 | 동작 |
|------|-----------|------|
| `PUT /:id/draft` | 초안 · 예약 | 본행을 제자리에서 고침(내용 + 플래그, `post_tags` 재설정, `updated_at = now`, `posts.revision` +1). `published_at` · `isPublished` 는 그대로. 예약 글은 엄격 검증(어기면 400, 쓰지 않음) |
| `PUT /:id/draft` | 공개(숨김 포함) | 작업본에만 씀(처음이면 `base_revision = posts.revision`, `revision` 1, 다음부터 +1, `saved_at = now`). 공개본 · `updated_at` 그대로 |
| `DELETE /:id/draft` | 작업본 있음 | 작업본 삭제 + `posts.revision` +1(버린 뒤 새 작업본이 옛 revision 문자열과 같아지는 ABA 방지). `updated_at` · `published_at` 그대로. 작업본이 없으면 `discarded:false`, 변경 없음 |
| `POST /:id/publish` | 초안 | 입력 `publishedAt`, 없으면 예전에 공개된 적이 있어 `published_at <= now` 면 그 값 보존, 아니면 `now`. 미래 시각이면 예약 |
| `POST /:id/publish` | 예약 | 입력 시각으로 변경(지난 시각이면 바로 공개). 시각이 없거나 null 이면 `now`(지금 발행) |
| `POST /:id/publish` | 공개 | 시각 보존(`now` 이하 입력은 받고 미래 입력은 400). 작업본 내용을 반영하는 "변경 발행" |
| `POST /:id/unpublish` | 공개 · 예약 | `isPublished = 0`. 미래 `published_at`(예약)은 NULL, 과거 값은 첫 공개 시각으로 보존. 이미 초안이면 내용만 저장 |

발행 · 발행 취소는 언제나 `content` 를 본행에 쓰고(플래그 포함) 태그를 다시 걸고 작업본을 지우며 `updated_at = now`, `posts.revision` +1 이다.

- **`POST /posts`**: `isPublished` 가 false 면 느슨하게 검증해 초안으로 만들고 `publishedAt` 은 무시(NULL). true 면 엄격 검증, `publishedAt` 이 없으면 `now`. 옛 요청 본문 `{ title, description, categoryId, tagIds, isPublished }` 도 그대로 유효하다. 응답은 `{ postId, status, publishedAt, revision: '0.0' }`(옛 클라이언트는 `postId` 만 읽는다).
- **`PUT /posts/:id`(레거시)**: 요청 필드는 모두 선택(`title` 1~255, `description` 1~300,000, `categoryId` 양의 정수(null 불가), `tagIds` 최대 50개(다른 쓰기 DTO 와 같음, 예전엔 상한 없음), 플래그, `publishedAt`, `revision`). 언제나 본행에 쓴다. `isPublished` 전이는 위 표의 발행 · 발행 취소 시각 규칙을 따르고, **공개 → 초안**(옛 에디터의 "임시저장")이면 작업본이 있을 때 요청에 없는 내용(제목 · 본문 · 카테고리 · 태그. 플래그 제외)을 작업본에서 합친 뒤 작업본을 지운다. 결과가 발행 상태이면서 내용이 바뀌거나 새로 발행하는 경우에만 결과 행 전체를 엄격 검증한다(이미 공개된 글의 플래그만 바꿀 때는 검증하지 않아, 오래된 행 때문에 숨김 토글이 막히지 않는다).
- **`updated_at` 규칙**: 내용 필드를 본행에 쓸 때만 `now` 로 바뀐다. `PUT /posts/:id` 가 플래그(`isHide`·`isNotice`·`isComment`)나 `isPublished` 만 보내면(내용 없이) `updated_at`·`published_at` 이 그대로이고 `posts.revision` +1 만 일어난다(**예전에는 항상 `updated_at` 을 바꿨다**). 옛 bblog 는 전체 내용을 보내므로 영향이 없다. SSR 어드민의 발행 · 공지 · 숨김 · 댓글 허용 토글은 `postService.toggleFlag(postId, flag)` 로 같은 함수(잠금 안에서 현재 값을 뒤집은 `PUT /posts/:id` 와 같은 처리)를 거치므로 규칙이 같다([../admin-features.md](../admin-features.md) §6-1). 발행 토글은 엄격 검증 · `published_at` 결정 · 공개 → 초안 때 작업본 합치기까지 레거시 PUT 과 같고, 내용을 함께 쓰는 `POST /:id/publish` · `unpublish` 와 달리 내용이 바뀌지 않으면 `updated_at` 을 올리지 않는다. `updated_at` 이 사이트맵의 `lastModified` 가 되므로 토글이 수정일을 올리지 않게 한 것이다.
- **리비전 규칙 요약**: 열린 에디터는 다른 곳(어드민 SSR 토글 포함)이 `posts.revision` 을 올리면 다음 저장에서 409 를 받는다. `force:true` 는 비교를 건너뛰고 지금 상태 기준으로 쓴다. 작업본은 `baseRevision !== posts.revision` 이면 `isStale` 이다.
- **존재 확인은 경량 쿼리로 한다**: `postService.delete` 의 선행 검사가 `getPostIdById`(`posts.postId` 1열, `LIMIT 1`)를 호출한다. 없으면 `null` → 라우트가 `BLOG_POST_NOT_FOUND`.
- `deletePost`(`compose/blog.ts`)는 `db.transaction` 이다. `comments` 를 `postId` 로 먼저 지운 뒤 `posts` 를 지운다(`comments.postId` 는 cascade 가 아님). `post_tags` · `post_drafts` 는 `ON DELETE CASCADE`.

- **`post_tags` 재설정은 차이만 쓴다**: `replacePostTags`(`compose/blog.ts`)는 잠근 트랜잭션 안에서 지금 태그를 읽어 빠진 쌍만 지우고(`postId` + `tagId IN`) 새 쌍만 넣는다. 태그가 그대로인 저장(자동 저장 대부분)은 읽기 한 번으로 끝나, `DELETE … WHERE postId` 가 잡던 gap lock 과 다른 글 저장의 INSERT 가 엇갈릴 여지를 줄인다.

### 댓글 공개 판정 · 마스킹
- `commentService.listByPostId(postId, viewer)`: `viewer` 는 `{ userId, isAdmin }` 또는 null(손님). admin 이 아니면 `getCommentTargetPost(postId)`(`isComment`·`isPublished`·`isHide`·`publishedAt` 만 조회)로 글을 확인해 없거나 `isPublicPost` 가 아니면 `null` → 라우트가 `BLOG_POST_NOT_FOUND`. admin 은 이 확인을 건너뛴다(없는 글이면 빈 배열). 정렬은 `created_at DESC, commentId DESC`.
- **비밀 댓글 마스킹은 서비스가 한다**(예전에는 compose 가 보는 사람과 무관하게 항상 `''` 로 바꿨다): `isHide` 댓글의 `comment` 는 `session.user.id === userId`(작성자 본인)이거나 admin 이면 원문, 그 밖이면 `''`. `isHide` 값은 그대로 내려간다. 그래서 이 엔드포인트의 응답은 보는 사람마다 다르다 — bblog 의 공개 렌더(ISR)는 쿠키 없이 불러야 하고, 쿠키를 싣는 클라이언트 fetch 만 작성자 본인 원문을 받는다.
- `commentService.create(viewer, input)`: 글 확인(없거나 비admin 이고 공개 아님 → `{ success:false, reason:'post_not_found' }`) → `isComment=false` 면 `reason:'comment_disabled'` → insert. 라우트가 각각 `BLOG_POST_NOT_FOUND`(404)·`FORBIDDEN`(403)으로 변환한다. 성공 응답은 종전과 같은 `{ commentId }`.
- `update(commentId, viewer, input)`/`delete(commentId, viewer)` 는 `getCommentById` 로 존재 확인 후 `existing.userId !== viewer.userId` 면 `reason: 'not_owner'`, 비admin 이고 글이 공개가 아니면(`getCommentTargetPost` + `isPublicPost`) `reason: 'post_not_found'` → 라우트가 모두 `BLOG_COMMENT_NOT_FOUND` 로 변환한다. 글을 내린 뒤 작성자가 수정 · 삭제 응답으로 "삭제가 아니라 비공개" 임을 구별하거나 비공개 글의 댓글을 계속 고치지 못하게 한 것이다. admin 은 글 상태를 보지 않는다. 성공 결과는 **서버가 그 댓글 행에서 읽은 `postId` 를 포함**한다(`update`/`delete` 응답 `{ success:true, postId }`, `adminDelete` → `{ commentId, postId }`, `adminUpdateHide` → `{ commentId, isHide, postId }`). bblog 는 무효화 태그 `comments:{postId}` · `post:{postId}` 를 이 값으로 만든다.

### 카테고리·태그
- `createCategory`/`createTag`(`compose/blog.ts`)는 INSERT 후 방금 넣은 행을 다시 SELECT 하지 않고, `$returningId()` 로 받은 PK 와 입력값으로 응답 객체를 조립한다(`{ categoryId, category, isHide: false }` · `{ tagId, tag }`). 응답에 `postCount` 는 없다.
- **`postCount`**: 목록 조회의 상관 서브쿼리(`createCategoryPostCountExpression`·`createTagPostCountExpression`)가 `createPublicPostCondition(now)` 로 공개 글만 센다(숨김 · 초안 · 예약 글은 세지 않음). 글이 없는 카테고리도 0 으로 나온다.
- **태그 목록의 공개 범위**: `tagDb.getTagList({ publicOnly })` — 라우트가 세션을 읽어 비admin 이면 `publicOnly: true` 로 부르고, compose 가 `EXISTS(post_tags ⨝ posts WHERE 공개 조건)` 를 걸어 공개 글이 붙은 태그만 고른다(글 수와 같은 `now`). 예약 · 초안에만 쓰인 새 태그 이름이 `postCount: 0` 으로 드러나던 것을 막는다. 카테고리는 미리 정한 이름이라 그대로 둔다(숨김 카테고리만 빠지고 글 수 0 인 카테고리는 나온다).

### TOOLS 공개 목록
- `toolService.listPublic()` → `getVisibleSiteTools()`(`compose/blog.ts`, `site_tools` 에서 `is_hide = false AND section = 'tools'`, `ORDER BY sort_order ASC, id ASC`, 컬럼 `id`·`slug`·`label`·`href`·`icon`·`sort_order`) → 행마다 `siteToolResponseSchema.safeParse` 를 통과한 것만 응답에 싣는다. `href` 가 https 가 아니거나 `icon` 이 허용 목록(`SITE_TOOL_ICONS` 22종) 밖인 행(DB 를 직접 고친 경우)은 에러 없이 빠진다. 응답은 세션을 읽지 않으므로 bblog ISR 이 그대로 캐시할 수 있다. 관리는 SSR 어드민 `/admin/blog/tools`([../admin-features.md](../admin-features.md) §6-6)와 `PUT /admin/site-links`, 초기 7행 · 소개 4행은 `scripts/seed-site-tools.ts`.

### 사이트 링크 (소개 · TOOLS)

- 원본은 `site_tools` 한 테이블이고 `section`(`about` · `tools`)으로 나눈다. 계약: bblog 레포 `docs/memory/site-links/01-plan-and-contract.md` 3 · 4절.
- `siteLinkService.listPublic()` → `getVisibleSiteLinks()`(`is_hide = false`, `ORDER BY sort_order ASC, id ASC`) → 구역별로 `siteLinkResponseSchemas[section].safeParse` 를 통과한 행만 `{ about, tools }` 로 싣는다. `mailto:` 는 about 에서만 통과한다.
- `getAdmin()` → 전체 행(숨김 포함)과 `version`. `version` 은 모든 행의 `id · section · label · href · icon · sort_order · is_hide` 를 id 순으로 늘어놓은 sha256 hex 다(저장하지 않는 파생 값).
- `replaceAll(input)`: ① 두 구역에 같은 id 가 두 번 나오면 잠그기 전에 400 `VALIDATION_ERROR` ② `runLockedSiteLinkWrite`(`compose/blog.ts`)가 한 트랜잭션에서 `site_tools` 전체를 `FOR UPDATE` 로 읽는다 ③ 해시가 `version` 과 다르거나 요청 id 가 DB 에 없으면 409 `BLOG_SITE_LINK_CONFLICT`(아무것도 쓰지 않음) ④ 요청에 없는 행 삭제 → 값이 바뀐 행만 `updated_at` 과 함께 수정 → `id: null` 행 생성(`slug = {section}-{무작위 8자}`, 기존 slug 는 유지) ⑤ 같은 트랜잭션에서 다시 읽어 GET 과 같은 모양으로 돌려준다. `sort_order = (배열 순서 + 1) * 10`. 서비스가 `SiteLinkWriteStore` 의 단위 쓰기를 조립하는 구조는 글 쓰기와 같은 계층 규칙 예외다.
- DTO 를 통과하지 못한 행(DB 를 직접 고친 경우)은 관리자 응답에도 빠지므로 다음 저장에서 지워진다.
- 링크 쓰기 규칙은 `service/domain/blog/site-link.ts` 의 `parseSiteLinkRequest`(중복 id 400) · `planSiteLinkWrite`(없는 id 409, 삭제 · 수정 · 생성 계획) · `applySiteLinkWrite`(쓰기) 세 함수로 나뉘어 있고 사이트 설정 저장도 같은 함수를 쓴다.

### 사이트 설정 (프로필 · 소개 · TOOLS)

- 프로필 원본은 `site_profile` 의 `id = 1` 행 하나다. 계약: bblog 레포 `docs/memory/site-links/02-profile-contract.md` 2 · 3절. SSR 어드민에는 프로필 화면이 없다(bblog `/settings` 에서만 고친다).
- `siteSettingsService.getPublic()` → 프로필(행이 없으면 null)과 `/site-links` 와 같은 공개 링크. `getAdmin()` → `{ version, profile, about, tools }`(링크는 숨김 포함).
- `version` = sha256 hex of `[프로필 7개 값(행이 없으면 null), 링크 지문]`. 링크 지문은 `/admin/site-links` 의 version 과 같은 행 목록이지만 감싸는 모양이 달라 두 version 은 서로 다르다. 프로필 값 하나만 바뀌어도 달라진다.
- `replaceAll(input)`: ① 중복 링크 id 는 잠그기 전에 400 ② `runLockedSiteSettingsWrite`(`compose/blog.ts`)가 한 트랜잭션에서 `site_profile` 행, `site_tools` 전체 순서로 `FOR UPDATE` 로 읽는다 ③ `version` 불일치 · 없는 링크 id 면 409 `BLOG_SITE_LINK_CONFLICT` — 이 검사가 모두 끝난 뒤에야 쓴다 ④ 프로필: 행이 없으면 `id = 1` 로 INSERT, 7개 값이 모두 같으면 쓰지 않고(`updated_at` 유지) 다르면 UPDATE ⑤ 링크: `/site-links` 와 같은 규칙 ⑥ 같은 트랜잭션에서 다시 읽어 GET 과 같은 모양으로 돌려준다. 어느 단계에서 실패해도 트랜잭션이 되돌린다.
- 검증(`dto/blog/site-settings.ts`, trim 뒤): name 1 ~ 100, handle 1 ~ 50, roleLabel 1 ~ 100, tagline 1 ~ 200, logBio 0 ~ 200, location 0 ~ 100, `startedOn` 은 `z.iso.date()`(실제 날짜, 2023-02-30 거절) 또는 null. 줄바꿈(`\n` · `\r` · U+2028 · U+2029)과 제어 문자는 trim 전에 검사해 앞뒤에 있어도 거절한다.
- 프로필 행이 없을 때 두 요청이 동시에 처음 저장하면 둘 다 빈 행을 잠그고(갭 잠금) 둘 다 INSERT 를 시도하므로 하나는 중복 키나 교착으로 실패한다(덮어쓰지 않음). 시드를 먼저 넣으면 생기지 않는다.

### 이미지 업로드 3단계 (b-hub ↔ upload-server)
1. `POST /api/blog/images/prepare`(admin) → `blogImageService.prepare(userId)` 가 `assetId`(uuid)·`s3Key = <assetId>.webp` 를 만들고 `HMAC-SHA256(UPLOAD_SERVER_SECRET)` 로 `uploadToken` 서명(TTL 10분). `uploadUrl = UPLOAD_SERVER_URL` 반환. **`UPLOAD_SERVER_SECRET` 이 비어 있으면 `prepare`·`complete` 둘 다 `SERVICE_NOT_CONFIGURED`(503)** 로 실패한다(`requireTokenSecret`) — 빈 시크릿으로 서명·검증해 아무 토큰이나 통과하는 것을 막는다.
2. 클라이언트가 원본 파일을 `deploy/upload-server` 로 업로드 → upload-server 가 webp 변환·R2 업로드 후 `POST {hubBaseUrl}/api/blog/images/complete` 로 콜백(`deploy/upload-server/blog-image-handler.ts`).
3. `blogImageService.complete` 가 토큰을 상수시간 비교로 검증 + `s3Key === <assetId>.webp` 확인 후 `image_assets` 로우 삽입, 공개 URL(`storageService.getUrl`) 반환. 토큰 불일치 시 `UNAUTHORIZED`, s3Key 불일치 시 `VALIDATION_ERROR`.

- complete 요청의 `width`/`height` 는 `int().nonnegative().nullable()` 이며 **`0` 은 `null` 로 변환**된다(`dto/blog/image.ts:16-27`). upload-server 는 sharp 메타데이터 추출에 실패하면 `0` 을 보내는데, 이전 `positive()` 스키마에서는 그 요청 전체가 400 으로 떨어져 업로드가 실패했다. `sizeBytes` 는 여전히 `int().positive()` 다.

### 썸네일 OG 이미지
- `createThumbnailRoute` → `postService.getByIdWithoutView(id, { publicOnly: true })`(`route/blog/thumbnail.ts`)로 **공개 글만** 조회해 제목/카테고리/첫 태그를 얻어(초안 · 예약 · 숨김 · 없는 글 · 숫자 아닌 id 는 렌더 전에 404 `BLOG_POST_NOT_FOUND` JSON — 쿠키를 보지 않으므로 admin 도 같다) 정적 그리드 배경 위에 satori(JSX→SVG) + resvg(SVG→PNG)로 1200×630 PNG 생성. 폰트는 `fontLoader.load('Noto Sans KR', 400/700)`. **조회수는 올리지 않는다.**
- **렌더 결과 캐시**: 라우트 팩토리가 `createCache<Buffer>({ maxSize: 20, defaultTtlMs: 1시간 })`(`service/shared/cache.ts`)를 1개 만들어 렌더된 PNG 를 담는다. 캐시 키는 **제목·카테고리·첫 태그**를 JSON 직렬화한 뒤 SHA-256 해시의 앞 16자다(게시글 id 가 아니다). 히트면 satori/resvg 를 돌리지 않고 같은 헤더(`Content-Type: image/png` + `Cache-Control: public, max-age=3600`)로 바로 응답한다. 저장은 **폰트가 1개 이상 로드된 렌더에만** 한다(전량 실패한 폴백 렌더는 캐시하지 않는다).
- 그리드 배경(`GRID_ELEMENT`)과 캔버스 크기·`Cache-Control` 문자열은 모듈 상수로 끌어올려 요청마다 다시 만들지 않는다. 산출 PNG 는 동일하다.
- 공개 필터는 `isPublicPost(row, now)`(발행 시각 포함)다. 예약 글은 시각이 지난 뒤에야 이미지가 나온다. 조회 단계의 404 가 렌더 캐시 조회보다 앞서므로, 비공개인 글의 이미지는 캐시에 같은 제목 · 카테고리 · 첫 태그의 다른 글 결과가 있어도 나가지 않는다.

### 메시지 피드
- `getMessagesByUserId`: `deleted_at IS NULL` 메시지를 페이지네이션 조회한다. **목록과 `COUNT(*)` 는 `Promise.all` 병렬**이고, 정렬은 `created_at` desc + `id` desc(2차 키)다.
- **이미지는 메시지별 N+1 이 아니라 한 번의 `IN` 조회**로 가져온다: 조회된 메시지 id 목록으로 `message_images`→`image_assets` 를 `inArray` 조인해 받고, 메모리에서 `messageId` 별 배열로 묶는다(메시지가 0건이면 쿼리를 보내지 않는다). **정렬은 `messageId`, `order IS NULL`(NULL 은 뒤), `order`, `imageId` 다**(`createMessageImageOrder`) — 즉 작성 순서(`POST /messages` 의 `imageIds` 순서)로 나온다. 예전 `imageId`(UUID) 사전순 계약을 의도적으로 뒤집은 것이다. 목록과 단건 조회(`insertMessage` 뒤 재조회) 모두 같은 정렬이다. 응답 필드(`id`/`url`/`mimeType`/`width`/`height`)와 URL 조립 방식은 그대로다.
- 응답은 `{ content, totalElements, totalPages, prev, next }`. 프로필은 `follows` 서브쿼리로 팔로워/팔로잉 수 계산하고, 응답에서는 `email` 을 뺀다(route 가 내보내기 전에 제거, `userProfileResponseSchema` 에도 없음).

## 환경변수

이 도메인이 쓰는 것(전부 optional, 미설정 시 폴백). 상세는 [../reference/env.md](../reference/env.md).

| 변수 | 용도 |
|------|------|
| `R2_END_POINT`, `R2_ACCESS_KEY_ID`, `R2_SECRET_ACCESS_KEY` | R2(S3) 클라이언트(`compose/shared.ts`) |
| `R2_BUCKET` | 버킷명(기본 `blog-cloud`) |
| `R2_CUSTOM_DOMAIN` / `R2_CUSTOME_DOMAIN` | 이미지 공개 CDN 도메인(기본 `https://blogimg.gumyo.net`) |
| `UPLOAD_SERVER_URL` | prepare 응답의 `uploadUrl` |
| `UPLOAD_SERVER_SECRET` | 업로드 토큰 HMAC 시크릿(prepare 서명 / complete 검증, 기본 `''`) |

## 에러 코드

`lib/error-code.ts` 중 blog 라우트/서비스에서 실제로 throw 하는 코드(`route/blog/*`·`service/domain/blog/*` grep 확인).

| 코드 | 메시지 | 발생 지점 |
|------|--------|-----------|
| `UNAUTHORIZED` | — | 세션 없음 / 업로드 토큰 검증 실패 |
| `FORBIDDEN` | — | admin 아님 / 이미지 삭제 시 허용되지 않은 `r2Key` / 댓글이 닫힌 공개 글에 댓글 작성 |
| `NOT_FOUND` | — | 프로필/메시지/이미지 에셋 없음 |
| `VALIDATION_ERROR` | — | complete 의 `s3Key` 불일치 / 쓰기 경로의 엄격 검증 실패(제목 · 본문 · 카테고리 필수) · 발행 시각 범위 밖 · 공개 글에 미래 시각 · 본문 검증 실패 |
| `SERVICE_NOT_CONFIGURED` | — | `UPLOAD_SERVER_SECRET` 비어 있음 / `GET /blog/tools` 의 `toolService` · `/blog/site-links` 의 `siteLinkService` · `/blog/site-settings` 의 `siteSettingsService` 배선 없음(503) |
| `BLOG_POST_NOT_FOUND` | 게시글을 찾을 수 없습니다 | 게시글 상세/수정/삭제/임시저장/발행/발행 취소/썸네일(비admin 이 비공개 글 요청 포함), 댓글 목록 · 작성(비admin 이 없는 글 · 공개 아닌 글), 숫자 아닌 id |
| `BLOG_CATEGORY_NOT_FOUND` | 카테고리를 찾을 수 없습니다 | 글 쓰기 경로에서 null 이 아닌 `categoryId` 가 없는 카테고리 |
| `BLOG_POST_CONFLICT` | 다른 곳에서 글이 바뀌었습니다 | 409. 임시저장 · 발행 · 발행 취소 · 레거시 PUT(`revision` 이 있을 때)에서 revision 문자열 불일치(`force` 아님), 또는 잠근 행의 조건부 UPDATE 가 0행 |
| `BLOG_SITE_LINK_CONFLICT` | 다른 곳에서 사이트 링크가 바뀌었습니다 | 409. `PUT /admin/site-links` · `PUT /admin/site-settings` 의 `version` 이 잠근 행(사이트 설정은 프로필 포함)의 해시와 다름, 또는 요청 링크 id 가 DB 에 없음 |
| `BLOG_COMMENT_NOT_FOUND` | 댓글을 찾을 수 없습니다 | 댓글 수정/삭제(비소유자 포함) |

- `BLOG_IMAGE_TOO_LARGE`(413)·`BLOG_IMAGE_INVALID_TYPE`(422) 는 `lib/error-code.ts` 에 정의(+메시지/상태 매핑)돼 있으나 현재 blog 라우트/서비스 어디서도 throw 하지 않는다(정의만 존재, grep 확인). 이미지 검증/처리를 upload-server 에 위임하므로 이미지 관련 코드도 blog 런타임에서 발생하지 않는다.
- 오류 응답 모양은 둘이다: 요청 본문 검증 실패는 hono-openapi 형식 400 `{ success:false, data, error: issues[] }`, 서비스 오류는 `{ success:false, error:{ code, message } }`(프로덕션에서는 `details` 없음). 새 환경변수는 없다.
- `IMAGE_PROCESS_FAILED` 는 `service/shared/image-processor.ts` 에서만 throw(10MB 초과 등). blog 런타임은 이미지 처리를 직접 하지 않으므로 이 도메인 라우트에서는 발생하지 않는다.

## 테스트

실행: `bun test <경로>` (전체: `bun test`).

- DTO: `tests/dto/blog/post.test.ts`, `comment.test.ts`, `category.test.ts`, `tag.test.ts`, `message.test.ts`, `image.test.ts`, `tool.test.ts`, `site-link.test.ts`(mailto 는 about 만, 구역마다 30개), `site-settings.test.ts`(프로필 길이 경계 · 실제 날짜 · 줄바꿈 · 제어 문자)
- 라우트: `tests/route/blog/post.test.ts`, `comment.test.ts`, `category.test.ts`, `tag.test.ts`, `message.test.ts`, `image.test.ts`, `admin.test.ts`, `thumbnail.test.ts`(렌더 캐시 히트·폰트 실패 시 미캐시, 비공개 글 404), `tool.test.ts`, `site-link.test.ts`(공개 응답에 숨김 없음, `/tools` 에 소개 링크가 섞이지 않음), `admin.test.ts` 의 `/site-links` · `/site-settings`(401 · 403 · 409 · 400), `site-settings.test.ts`(공개 응답 모양, 프로필 없으면 null)
- 서비스: `tests/service/domain/blog/post.test.ts`(공개 판정 누출 회귀 · 쓰기 전이 · 409 · 예약 글 임시저장의 엄격 검증 · 잠근 뒤의 `now` · 어드민 플래그 토글 `toggleFlag`), `comment.test.ts`(공개 필터 · 비밀 댓글 마스킹 · 비공개 글 댓글의 수정 · 삭제 404), `message.test.ts`, `blog-image.test.ts`, `tool.test.ts`, `site-link.test.ts`(추가 · 수정 · 삭제 · 순서 · 숨김 · 구역 이동 · version 불일치 409 · 없는 id 409 · 중복 id 400 · 바뀌지 않은 행 유지), `site-settings.test.ts`(프로필 · 링크 원자적 저장 — 링크 409 · 400 이면 프로필도 그대로, version 이 프로필 변경 감지, 행이 없으면 생성, 값이 같으면 쓰지 않음)
- compose(쿼리 형태·병렬성): `tests/compose/blog.test.ts` — 목록/카운트 병렬, 목록 SQL 의 `published_at <=` 조건과 바인딩 시각, 검색 3갈래 `OR`, `tagMatch=all` 의 `COUNT(DISTINCT)`, 태그 상관 서브쿼리, 카테고리 · 태그 `postCount` 서브쿼리와 공개 범위 태그 `EXISTS`, 쓰기 트랜잭션(`FOR UPDATE`) · `post_tags` 차이 쓰기, 프로필에 `email` 미선택, 메시지 이미지 일괄 조회와 정렬, 카테고리·태그 생성 응답. 실제 MySQL 에서는 실행하지 않는다
- 스크립트: `tests/scripts/backfill-post-published-at.test.ts`, `seed-site-tools.test.ts`, `seed-site-profile.test.ts`(멱등), `widen-post-description.test.ts`
- 공개 판정 lib: `tests/lib/post-visibility.test.ts`, `markdown-text.test.ts`, `markdown-images.test.ts`
- 공유(참고): `tests/service/shared/markdown.test.ts`, `image-processor.test.ts`, `image-generator.test.ts`, `font-loader.test.ts`
- SSR 어드민(참고): `tests/page/admin/blog.test.ts`, `tools.test.ts`, `db-posts.test.ts`(상태 열 · 작업본 여부가 lib 의 revising 조건 · 상태 필터 SQL · TOOLS 이동), `db-toggle.test.ts`. 글 플래그 토글의 규칙은 서비스 테스트(`toggleFlag`)에 있다

## 주의사항 / 함정

- **공개 가시성은 서버가 강제한다**: 목록·상세·이웃·피드·댓글·썸네일·카테고리/태그 글 수 모두 공개 조건(`isPublished=1 AND isHide=0 AND published_at <= now`)으로 좁혀진다(위 [핵심 흐름](#게시글-목록상세읽기-경로)). 클라이언트가 `?isPublished=false`·`?status=draft` 를 보내도 비admin 이면 무시되고, 비공개 글의 id 로 상세를 요청하면 404 다. admin 판정은 세션 쿠키 기반이라 admin 쿠키가 전달되는 경로(예: 옛 bblog 의 서버 fetch)는 비공개 글도 본다. **썸네일은 쿠키를 보지 않으므로 admin 도 공개 글만** 받는다.
- **`published_at` 이 NULL 인 발행 행은 안 보인다**: `isPublished=1` 인데 `published_at` 이 NULL 이면 JS 판정(`derivePostStatus`)으로 `scheduled` 이고 SQL 공개 조건(`published_at <= now`)에도 걸리지 않아 어디에서도 공개되지 않는다(fail-closed). 상태 필터 · 개수의 `scheduled` SQL 도 `published_at IS NULL OR published_at > now` 로 이 행을 넣어 표시와 같게 맞췄다(admin 개수 `published + scheduled + draft + hidden` = 전체 글 수, SSR 어드민의 '예약' 필터에도 나온다). 백필 이후 새로 생기지 않지만 옛 코드가 운영 중인 동안 발행한 글이 이렇게 남을 수 있으므로 배포 직전과 직후에 백필을 돌린다([운영 반영 절차](#운영-반영-절차)).
- **제자리 저장은 "아직 공개 전" 조건을 UPDATE 에 함께 건다**: 초안 · 예약 글을 본행에 저장할 때(`notPublishedAt`) `WHERE` 에 `isPublished = 0 OR published_at IS NULL OR published_at > now` 를 더해, 잠금을 잡고 읽은 뒤 예약 시각이 도래한 경우를 걸러낸다. 0행이면 409 로 끝난다. 이 조건은 `lib/post-visibility.ts` 의 `createNotPublishedCondition(now)`(공개 판정의 부정형)이다.
- **예약 글은 크론 없이 시각으로 공개된다**: 시각이 도래해도 별도 작업이 `isPublished` 를 바꾸지 않는다. 읽기 경로가 요청마다 `published_at <= now` 로 판정한다. bblog 는 읽기 경로를 `revalidate = 300` 으로 두어 시각 도래를 반영한다(계획 2.2, 최대 약 5분 지연).
- **조회수 증가 부작용**: `getById` 는 **공개 글**일 때만 호출마다 `views` 를 +1 한다(초안 · 예약 · 숨김 글을 admin 이 열어도 오르지 않는다). 중복 방지 로직은 없다. 썸네일 라우트는 `getByIdWithoutView` 로 분리돼 조회수에 영향을 주지 않는다.
- **`categoryId` 는 null 일 수 있다**: 초안은 카테고리 없이 저장된다. 목록 · 상세 · 이웃 · 피드의 `categoryId`·`categoryName` 이 null 일 수 있고(공개 글은 항상 값이 있다), 엄격 검증이 공개 · 예약 글에 카테고리를 강제한다.
- **응답 필드 추가는 하위 호환이다**: 글 목록 · 상세의 `publishedAt`·`status`·`excerpt`·`readingMinutes`·`commentCount`·`hasDraft`, 쓰기 응답의 `status`·`publishedAt`·`revision`, 댓글 수정 · 삭제 · admin 응답의 `postId`, 카테고리 · 태그 목록의 `postCount` 는 모두 필드 추가라 옛 소비자가 읽던 키는 그대로다.
- **admin JSON 의 `postsCount` 는 항상 0**: `GET /api/blog/admin/users` 의 `postsCount` 는 `sql<number>\`0\`` 리터럴이다(`compose/blog.ts` 의 `adminDb.getAllUsers`). `posts` 테이블에 작성자 컬럼이 없어(`db/schema.ts:126-140` — `categoryId`·`title`·`description`·플래그만) 사용자별 게시글 수를 셀 수 없다. 필드를 없애면 응답 계약이 바뀌므로 값 0 을 유지한다(감사 E-13, 보류).
- **댓글 숨김 = 본문 마스킹은 보는 사람 기준이다**: `isHide` 댓글의 `comment` 는 작성자 본인과 admin 에게만 원문이고 그 밖에는 `''` 다(로우 자체와 `isHide` 값은 유지). 서비스가 마스킹하므로 `getCommentsByPostId`(compose)는 원문을 그대로 돌려준다 — 다른 호출자가 이 compose 메서드를 직접 쓰면 마스킹이 빠진다. 응답이 보는 사람마다 달라지므로 쿠키를 실어 부르면 CDN · ISR 캐시에 작성자 원문이 들어갈 수 있다.
- **동점 정렬은 id 로 고정된다**: 댓글 목록은 `created_at` desc + `commentId` desc, 메시지 피드는 `created_at` desc + `id` desc 다(`compose/blog.ts`). `posts(isPublished, isHide, created_at)`·`comments(postId, created_at)`·`messages(userId, deleted_at, created_at)` 인덱스가 추가되면서 같은 초에 저장된 행이 filesort 대신 인덱스 순으로 나올 수 있어, 2차 키로 순서를 결정적으로 고정했다(동점이 아닌 행의 순서는 불변). 인덱스 자체는 [../reference/db-schema.md](../reference/db-schema.md) 참조.
- **피드 이미지 순서는 작성 순서다**(2026-12-16 변경): 정렬이 `messageId`, `order IS NULL`, `order`, `imageId` 라 `message_images.order`(저장 시 `imageIds` 인덱스) 순으로 나오고 `order` 가 NULL 인 옛 행만 `imageId` 사전순으로 뒤에 온다. 예전(`imageId` UUID 사전순) 계약을 의도적으로 뒤집은 것이며, 이미지를 여러 장 올린 옛 메시지는 순서가 바뀔 수 있다.
- **썸네일 캐시 키에 폰트 가용성이 없다**: 키는 제목·카테고리·첫 태그뿐이라, 두 웨이트 중 하나만 로드된 렌더도 최대 1시간(LRU 20) 재사용될 수 있다. 폰트가 전량 실패한 렌더만 캐시에서 제외된다. 서로 다른 게시글이라도 제목·카테고리·첫 태그가 모두 같으면 같은 캐시 항목을 공유한다(이미지에 게시글 id 가 그려지지 않으므로 결과는 동일하다).
- **마크다운 미배선**: `service/shared/markdown.ts`(마크다운→HTML + `<script>`/이벤트핸들러/위험 href sanitize)는 자체 테스트 외에 compose/route/page 어디에도 import 되지 않는다(grep 확인). 게시글 `description` 은 raw text 로 저장·반환되며, HTML 렌더링은 프론트 책임이다. 서버에서 마크다운/삭제소독을 태우려면 이 서비스를 compose 에 배선해야 한다.
- **imageProcessor 미사용**: `composeBlog` 는 `imageProcessor`(sharp)를 인자로 받지만 본문에서 호출하지 않는다. webp 변환은 `deploy/upload-server` 에서 일어난다.
- **메시지 작성은 트랜잭션**: `insertMessage`(`compose/blog.ts`)가 `messages` INSERT 와 `message_images` INSERT 를 한 트랜잭션으로 묶고, 두 행의 `created_at`/`updated_at` 에 같은 `now` 를 쓴다. 이미지 연결이 실패하면 메시지도 남지 않는다.
- **`imageIds` 는 UUID 로 검증**: `messageCreateSchema.imageIds` 가 `z.array(z.uuid())` 다(`dto/blog/message.ts`). 임의 문자열이 `message_images.image_id` 로 들어가는 것을 DTO 경계에서 막는다.
- **메시지 이미지 URL 하드코딩**: `compose/blog.ts` 의 메시지 이미지 URL은 `storageService.getUrl` 대신 `https://blogimg.gumyo.net/${r2Key}` 를 직접 문자열로 조립한다(이미지 에셋 목록은 `getUrl` 사용). CDN 도메인을 바꾸면 두 경로가 어긋날 수 있다.
- **thumbnail 라우트도 `/blog/posts` 에 마운트**: `createPostRoute` 와 `createThumbnailRoute` 가 같은 접두사에 붙는다(경로가 `/:id` vs `/:id/thumbnail` 로 달라 충돌 없음).
- **작업본의 플래그가 그 뒤의 토글을 되돌릴 수 있다(남은 위험)**: 작업본에는 내용과 함께 `isNotice`·`isHide`·`isComment` 가 저장되고, 발행(`POST /:id/publish`)은 요청 `content` 의 플래그로 본행을 덮는다. 작업본을 둔 채 SSR 어드민이나 숨김 토글로 글을 내리면(`posts.revision` +1) 에디터는 다음 저장에서 409 를 받고 작업본은 `isStale` 이 되지만, 그 작업본(옛 `isHide=false`)을 불러 그대로 발행하면 내렸던 글이 다시 공개된다. 서버는 경고(`isStale`)만 하고 막지 않는다. 플래그를 작업본에서 빼거나 stale 작업본의 플래그를 본행 기준으로 바꾸는 안은 사용자 결정 대기다.
- **검색 · 댓글 쓰기 레이트 리밋(2026-12-18)**: `GET /blog/posts` 는 `keyword` 가 있고 admin 이 아닐 때만 클라이언트 IP(`lib/client-ip.ts`) 기준 분당 30회, `POST /blog/comments` · `PATCH /blog/comments/:id` 는 로그인 사용자 id 기준 분당 5회 · 하루 50회(admin 제외, 401 판정이 먼저)다. 리미터는 `composeBlog` 가 만들고 `REDIS_URL` 이 있으면 공유 스토어를, 없으면 인스턴스 메모리를 쓴다(서버리스 인스턴스마다 따로 센다). 초과 시 429 `RATE_LIMIT_EXCEEDED` 와 `X-RateLimit-*` 헤더. bblog 가 서버에서 대신 부르는 검색은 bblog 함수의 송신 IP 로 세므로 사실상 bblog 전체 검색의 상한이 된다(방문자별 제한은 Vercel Firewall 몫). 키워드 없는 목록 · 피드 · 상세는 ISR 요청을 막지 않도록 여전히 한도가 없다.
- **피드 · 전체 본문 목록은 한도가 없다(남은 위험)**: `GET /blog/posts/feed`(기본 `limit` 5000, 행마다 `LEFT(description, 4000)` · 태그 JSON 서브쿼리 · 요약), `GET /blog/posts?limit=100&view=full`(본문 전체 요약 · 읽는 시간 계산)은 인증 없이 반복할 수 있다. IP 기준 한도는 bblog 서버(같은 Vercel IP 대역)의 ISR 요청까지 막을 수 있어 걸지 않았다. 늘면 CDN 캐시(`s-maxage`), 피드 기본값 축소, FULLTEXT 인덱스를 검토한다.

## 운영 반영 절차

> 2026-12-16 기준. 구현 계획 8절(배포 순서)의 b-hub 쪽 실행 기록이다. DB 에 닿는 명령은 사용자(또는 메인 세션)가 `.env.production.local` 과 `--env-file` 로 실행하고, 값은 출력하지 않는다.

1. **스키마는 이미 운영 DB 에 반영돼 있다**(2026-12-16). `db:push` 로 `post_drafts`·`site_tools` 생성, `posts.published_at`·`revision` 추가, `posts.categoryId` NULL 허용, FK 2개·인덱스 2개를 넣었고(재실행 시 "No changes detected"), `posts.description` 은 push 가 아니라 `scripts/widen-post-description.ts` 로 longtext 로 넓혔다(push 가 `truncate table posts` 를 실행 목록에 넣었기 때문 — [../bug/2026-12-16-drizzle-push-text-to-longtext-truncate.md](../bug/2026-12-16-drizzle-push-text-to-longtext-truncate.md)). 새 코드를 올릴 때 스키마 작업은 없다. 스키마 · 시드 이력은 [../reference/db-schema.md](../reference/db-schema.md) "2026-12-16 프로덕션 반영 이력".
2. **새 코드를 운영에 올리기 직전에 발행 시각 백필을 다시 돌린다.** 운영 중인 옛 코드는 글을 발행해도 `published_at` 을 채우지 않는다. 새 코드의 공개 판정은 `published_at IS NULL` 인 발행 글을 예약(비공개)으로 취급하므로, 백필 없이 올리면 그 사이 옛 코드로 발행한 글이 목록 · 상세 · 피드 · 썸네일에서 사라진다. 순서:
    - `bun --env-file=.env.production.local run scripts/backfill-post-published-at.ts --dry-run` 으로 대상 건수를 본다(2026-12-16 첫 실행은 28건이었다).
    - 대상이 있으면 `--dry-run` 없이 실행한다(`published_at = created_at`, 멱등).
    - 곧바로 새 코드를 배포하고, **배포 직후 백필을 `--dry-run` 없이 한 번 더 실행한다**(멱등. 백필과 배포 사이에 옛 코드로 발행된 글을 잡는다). 이어서 `--dry-run` 으로 대상이 0건인지 확인한다. 그 사이 남은 행은 공개되지 않고 어드민에는 '예약' 으로 보인다.
    - 배포 뒤 무인증 스모크: `/api/health`, `/api/blog/posts`, `/api/blog/posts/feed`, `/api/blog/tools` 가 200 이고, 운영 중인 옛 bblog 의 목록 · 상세 · 사이트맵 · 에디터 · 댓글이 그대로 동작하는지 본다.
3. **시드(`scripts/seed-site-tools.ts`)는 이미 7건을 넣었다.** 재실행해도 이미 있는 slug 는 건드리지 않는다(멱등). TOOLS 를 바꿀 때는 어드민 `/admin/blog/tools` 나 bblog `/settings` 를 쓴다.
5. **사이트 링크(2026-12-17, `site_tools.section` 추가)는 이 순서로 반영한다: `db:push` → b-hub 배포 → 시드.**
    - `bun --env-file=.env.production.local run db:push` 로 `section varchar(20) NOT NULL DEFAULT 'tools'` 하나만 추가되는지 미리 보기에서 확인하고 적용한다(기존 7행은 `tools` 가 된다). 그 밖의 변경이 실행 목록에 있으면 멈춘다.
    - b-hub 를 배포한다. 새 코드는 `GET /tools` 에 `section = 'tools'` 만 준다.
    - 그다음에 `bun --env-file=.env.production.local run scripts/seed-site-tools.ts --dry-run` 으로 추가 대상이 소개 4건(`github` · `resume` · `portfolio` · `email`)인지 보고 `--dry-run` 없이 실행한다(멱등). **배포 전에 시드하면 옛 코드가 section 을 보지 않아 소개 링크를 TOOLS 로 내보낸다.**
    - 스모크: `/api/blog/tools` 에 소개 링크가 없고, `/api/blog/site-links` 가 `{ about: 4건, tools: 7건 }` 인지 본다.
    - 되돌리기: 컬럼 추가뿐이라 코드만 되돌려도 되지만, 시드 뒤에 옛 코드로 되돌리면 소개 링크가 TOOLS 에 보인다. 그때는 어드민에서 소개 행을 숨긴다.
6. **사이트 프로필(2026-12-17, 새 테이블 `site_profile`)은 이 순서로 반영한다: `db:push` → 시드 → b-hub 배포 → bblog 배포.** 5번(사이트 링크)이 먼저 끝나 있어야 한다.
    - `bun --env-file=.env.production.local run db:push` 미리 보기에서 `CREATE TABLE site_profile` 하나만 있는지 확인하고 적용한다. 그 밖의 변경(특히 `truncate` · `drop`)이 실행 목록에 있으면 멈춘다.
    - `bun --env-file=.env.production.local run scripts/seed-site-profile.ts --dry-run` 으로 "프로필 행이 없습니다" 를 보고 `--dry-run` 없이 실행한다. 행이 있으면 건드리지 않는다(멱등). 옛 코드는 이 테이블을 읽지 않으므로 배포 전에 시드해도 된다.
    - b-hub 를 배포한다. 스모크: `/api/blog/site-settings` 가 200 이고 `profile` 이 시드 값이며 `about` · `tools` 가 `/api/blog/site-links` 와 같은지, `/api/blog/site-links` · `/api/blog/tools` 모양이 그대로인지 본다.
    - 그다음에 bblog 를 배포한다(새 bblog 는 `/site-settings` 를 부른다. 실패하거나 `profile` 이 null 이면 코드 기본값을 쓰므로 순서가 어긋나도 화면은 깨지지 않는다).
    - 되돌리기: 새 테이블 추가뿐이라 코드만 되돌려도 된다. 옛 코드는 `site_profile` 을 읽지 않는다.
4. **되돌리기**: 이번 스키마 변경은 추가형(새 컬럼 · 새 테이블 · NULL 허용 · 컬럼 확장)이라 코드만 이전 버전으로 되돌려도 된다. 옛 코드는 새 컬럼 · 테이블을 읽지 않는다. 되돌린 뒤에도 옛 코드는 `published_at` 을 채우지 않으므로 이후 발행한 글에는 2번의 백필이 다시 필요하다.

### 옛 bblog 와 함께 도는 동안의 주의

새 bblog 가 올라가기 전까지 운영 중인 옛 bblog 는 새 API 를 모르고 옛 요청 · 응답 키만 쓴다. 하위 호환은 유지되지만 아래 동작 차이가 있다.

- **옛 에디터의 "임시저장"**: 옛 에디터는 `PUT /posts/:id` 에 `isPublished:false` + 전체 내용을 보낸다. 공개 글이면 **글이 비공개 초안으로 내려간다**(첫 공개 시각 `published_at` 은 보존). 새 에디터에서 만든 작업본이 있으면 요청에 없는 내용(제목 · 본문 · 카테고리 · 태그 중 요청에 없는 것)을 작업본에서 합친 뒤 작업본을 지운다. 옛 에디터를 쓰는 동안은 공개 글을 "임시저장" 하지 않는다.
- **옛 에디터로 공개 글 수정**: 공개본을 바로 고친다(옛 동작). 이때 작업본이 있으면 남고 `isStale` 이 된다.
- **예약 글은 옛 bblog 가 도는 동안 만들지 않는 편이 안전하다**: 옛 bblog 의 목록 요청은 admin 쿠키가 실려도 `isPublished=true&isHide=false` 레거시 불리언이 시각 조건(`published_at <= now`)으로 걸러지므로 예약 글이 목록 · 사이트맵에 섞이지 않는다(2026-12-16 변경). 그러나 admin 쿠키로 옛 bblog 의 해당 글 상세를 열면 상세는 admin 에게 보이고, 옛 bblog 의 상세 ISR 캐시에 남을 수 있다.
- **응답 변화(옛 소비자가 읽는 키는 그대로)**: 목록 정렬이 `published_at DESC` 로(백필이 `published_at = created_at` 이라 기존 글 순서는 같다), 검색이 제목 · 본문 · 태그로 넓어지고 `keyword` 가 100자로 제한되며, 조회수는 공개 글에서만 오른다. 댓글 목록은 없는 글이나 비공개 글에 비admin 이 요청하면 404 다(옛 bblog 는 존재하는 공개 글에서만 부른다). 프로필 응답에서 `email` 이 빠졌다(옛 bblog 의 해당 화면은 어떤 라우트에도 렌더되지 않는다). 태그 목록은 비admin 에게 공개 글이 붙은 태그만 준다(옛 bblog 의 에디터 태그 선택은 `credentials: 'include'` 클라이언트 fetch 라 admin 으로 전체를 받는다). `PUT /posts/:id` 의 `tagIds` 는 50개까지다.
- **`GET /api/blog/tools`**: 옛 bblog 는 부르지 않는다. 새 bblog(`getSiteTools()`)가 올라간 뒤부터 쓰인다. 새 bblog 는 이 엔드포인트와 `/posts/feed` · `/admin/*` · 새 응답 필드가 없으면 동작하지 않으므로 반영 순서는 스키마 → b-hub → bblog 다.

## 관련 문서

- [../deploy.md](../deploy.md) — R2·CDN, `deploy/upload-server`(이미지 수신·webp·R2·complete 콜백) 상세
- [../reference/db-schema.md](../reference/db-schema.md) — 전체 테이블/컬럼 정의
- [../reference/env.md](../reference/env.md) — 전체 환경변수
- [../admin-features.md](../admin-features.md) — SSR 어드민(`/admin/blog`(Posts · Tools 포함), `/admin/messages`) 기능
- [../reference/consumer-contracts.md](../reference/consumer-contracts.md) — bblog 소비자 계약(§1.2 ~ §1.10)
- [../reference/lib-utilities.md](../reference/lib-utilities.md) — `lib/post-visibility.ts` 등 공개 판정 lib
- [../utils/index.md](../utils/index.md) — 운영 반영 스크립트
- [../hono-reference.md](../hono-reference.md) — 라우트/OpenAPI/에러·응답 헬퍼 패턴
- [../DESIGN.md](../DESIGN.md) — 블로그 프론트 디자인 시스템(프론트 소비 측)
