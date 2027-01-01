# DB 의 구조와 접속

작성: 2026-12-26. 표를 만들고 바꾸는 방법, 앱의 표를 더하는 규칙, 접속 풀과 시간 제한을 적는다.

## 1. 마이그레이션

구조는 `database/migrations` 의 파일이 정한다. `sqlx::migrate!` 가 실행 파일에 넣고, 적용한 기록은 DB 의 `hub_migration` 표에 남는다. 서버는 구조를 바꾸지 않는다. 시작할 때 자기가 아는 파일이 모두 적용됐는지만 보고, 빠진 것이 있으면 이름을 적고 끝난다. DB 에 접속하지 못하면 경고만 남기고 시작한다. DB 에만 있는 더 새로운 기록은 문제로 보지 않는다. 되돌린 옛 이미지도 떠야 하기 때문이다.

| 명령 | 하는 일 |
| --- | --- |
| `/hub migrate --check` | 적용할 파일과 먼저 정리할 것을 보인다. 아무것도 바꾸지 않는다. 정리할 것이 있으면 실패로 끝난다 |
| `/hub migrate` | 같은 확인을 먼저 하고, 정리할 것이 없을 때만 차례로 적용한다 |
| `/hub migrate --baseline 20261226000000` | 표가 이미 있는 DB 에 첫 파일을 적용한 것으로 적는다. 기록이 없는 DB 에서 한 번만 쓰고 다른 번호는 받지 않는다 |

`DATABASE_URL` 만 있으면 된다. 표를 바꿀 권한이 있는 계정이 따로 있으면 그 주소를 이 명령에만 준다. 서버의 계정에는 `hub_migration` 을 읽는 권한이 필요하다. 한 번에 한 곳에서만 실행된다. 다른 곳에서 도는 중이면 아무것도 하지 않고 그렇게 알린다. 끝날 때는 실패했더라도 잠금을 직접 푼다. 접속만 끊으면 DB 가 늦게 알아차려, 곧바로 다시 실행한 것이 막힌다. DB 에 이 이미지가 모르는 번호가 있으면 알리기만 하고 계속한다. 그래서 몇 버전 앞의 이미지도 배포할 수 있다.

### 지금 있는 파일

| 파일 | 내용 | 먼저 확인하는 것 |
| --- | --- | --- |
| `20261226000000_hub_baseline` | 원본 b-hub 가 운영에서 쓰는 구조. 표 53개 | |
| `20261226000100_hub_comment_moderation` | `comments.moderated_at` | |
| `20261226000200_hub_post_create_key` | `posts.create_key` 와 유일 제약 | |
| `20261226000300_hub_tag_names` | 태그 이름의 조합 규칙과 유일 제약 | 새 규칙에서 같은 이름이 되는 태그 |
| `20261226000400_hub_category_names` | 카테고리 이름의 조합 규칙과 유일 제약 | 새 규칙에서 같은 이름이 되는 카테고리 |
| `20261226000500_trender_create` | trender 의 표 10개 | `user.id` 의 정렬 규칙이 DB 의 기본값과 같은지 |
| `20261226000600_hub_verification_identifier` | `verification.identifier` 를 255자와 색인으로 | 255자를 넘는 값 |
| `20261226000700_hub_domain_switch` | 앱의 스위치 `domain_switch`. 다섯 앱을 모두 `off` 로 넣는다 | |
| `20261226000800_hub_request_service` | `api_request_log.service` 와 색인 | |
| `20261226000900_hub_job_run` | 정기 작업의 실행 기록 `job_run` | |
| `20261226033500_hub_account_identity` | `account` 의 두 열을 `varchar` 로 바꾸고 `(provider_id, account_id)` 유일 제약 | 겹친 로그인 수단, 길이를 넘는 값 |
| `20261227000100_hub_site_session` | 다른 도메인에 있는 사이트의 세션 `site_session`. hub 로 들어온 것과 앱의 비밀번호로 들어온 것을 함께 담는다 | `user.id` 와 `session.id` 의 정렬 규칙이 DB 의 기본값과 같은지 |
| `20261227000200_hub_account_merge` | 앱의 옛 계정을 hub 사용자에 잇는 목록 `account_merge` | `user.id` 의 정렬 규칙이 DB 의 기본값과 같은지 |
| `20261227001000_luck_create` | luck 의 표 | 없음 |
| `20261227002000_iidx_create` | iidx 의 표 14개 | `user.id` 의 정렬 규칙이 DB 의 기본값과 같은지 |
| `20261227003000_trip_create` | trip 의 표 42개와 게시판 세 행. 원본의 마이그레이션으로 만든 구조에서 사용자 표 넷을 `trip_profile` 로 바꿨다 | `user.id` 의 정렬 규칙이 DB 의 기본값과 같은지 |
| `20261227004000_rbms_create` | rbms 의 표 43개 | `user.id` 의 정렬 규칙이 DB 의 기본값과 같은지 |
| `20261227005000_lazy_create` | lazy 의 표 2개 | `user.id` 의 정렬 규칙이 DB 의 기본값과 같은지 |
| `20261227103000_hub_metrics_device` | 기기의 지금 상태 `metrics_device` | 없음 |
| `20261227103100_hub_metrics_log` | 기기가 보낸 기록 `metrics_log` | 없음 |
| `20261227111000_hub_mail_folder_count` | `mail_messages` 의 폴더 색인에 읽음 여부를 더한다. 폴더의 메일을 셀 때 본문이 든 행을 읽지 않는다 | 없음 |
| `20261227124000_trip_post_rating` | 후기의 평점 `trip_post.rating` | 없음 |
| `20261227124100_trip_post_deleted_by` | 글을 지운 사람 `trip_post.deleted_by`. 관리자가 지운 글을 찾아 되돌리는 데 쓴다 | 없음 |
| `20261228050000_hub_api_token_permissions` | API 토큰의 권한 `api_token.permissions` 와 마지막 네 글자 `api_token.last4`. 전에 만든 토큰은 둘 다 NULL 이다 | 없음 |
| `20261228050100_hub_api_limit` | API 토큰의 요청 한도 `api_limit`(사용자마다), `api_limit_default`(기본값) | `user.id` 의 정렬 규칙이 DB 의 기본값과 같은지 |
| `20261229033500_memo_create` | 메모의 표 4개: `memo_space`, `memo_page`, `memo_change`, `memo_mutation` | `user.id` 의 정렬 규칙이 DB 의 기본값과 같은지 |
| `20261229065500_memo_document` | 메모의 본문 `memo_document`. 합친 Yjs 상태와 목록에 보일 글 | 없음 |
| `20261229065501_memo_document_update` | 아직 합치지 않은 본문의 조각 `memo_document_update` | `user.id` 의 정렬 규칙이 DB 의 기본값과 같은지 |
| `20261229065502_memo_block` | 본문을 블록으로 읽는 표 `memo_block`. 본문에서 다시 만들 수 있다 | 없음 |
| `20261229065503_memo_link` | 메모에서 메모로 가는 링크 `memo_link`. 본문에서 다시 만들 수 있다 | 없음 |
| `20261229074300_hub_asset_purpose` | `cloud_assets` 에 `purpose`(드라이브와 메모)를 더하고, 같은 내용의 파일을 용도마다 하나씩 둔다. 유일 제약을 새로 만드느라 표가 잠깐 쓰기를 막을 수 있다 | 없음 |
| `20261229074301_memo_file` | 메모의 첨부 `memo_file`. 내용은 `cloud_assets` 에 있다 | 없음 |
| `20261229074302_memo_file_page` | 어느 본문이 그 첨부를 쓰는지 `memo_file_page`. 본문에서 다시 만들 수 있다 | 없음 |
| `20261229080500_memo_tag` | 메모의 태그와 색 `memo_tag` | `user.id` 의 정렬 규칙이 DB 의 기본값과 같은지 |
| `20261229080501_memo_page_tag` | 어느 메모에 그 태그가 있는지 `memo_page_tag`. 본문에서 다시 만들 수 있다 | 없음 |
| `20261229080502_memo_search` | 검색할 글 `memo_search`. 본문에서 다시 만들 수 있다 | 없음 |
| `20261229080503_memo_page_state` | 사용자마다의 즐겨찾기와 마지막에 연 때 `memo_page_state` | `user.id` 의 정렬 규칙이 DB 의 기본값과 같은지 |
| `20261229083000_memo_version` | 메모의 버전 `memo_version`. 그때의 문서 전체가 있어 메모의 표 가운데 가장 커진다 | `user.id` 의 정렬 규칙이 DB 의 기본값과 같은지 |
| `20261229083001_memo_activity` | 누가 언제 무엇을 했는지 `memo_activity` | `user.id` 의 정렬 규칙이 DB 의 기본값과 같은지 |
| `20261229093000_memo_publication` | 누구나 보는 메모의 주소와 설정 `memo_publication` | 없음 |
| `20261229103000_memo_webhook` | 메모의 변화를 알릴 주소 `memo_webhook`. 비밀은 `AI_ENCRYPTION_KEY` 로 암호화한다 | `user.id` 의 정렬 규칙이 DB 의 기본값과 같은지 |
| `20261229103001_memo_webhook_delivery` | 보낸 것과 보낼 것 `memo_webhook_delivery`. 30일 뒤에 지운다 | 없음 |
| `20261229113000_memo_chunk` | 질문에 답할 때 찾는 본문의 조각 `memo_chunk` | 없음 |
| `20261229113001_memo_embedding` | 조각의 벡터 `memo_embedding` | 없음 |
| `20261229113002_memo_index` | 색인을 켠 사용자와 만드는 곳 `memo_index` | 없음 |
| `20261229113003_memo_index_model` | hub 가 쓰는 색인 모델 `memo_index_model` | 없음 |
| `20261229123000_memo_ask` | 메모에 관한 대화 `memo_ask` | `user.id` 의 정렬 규칙이 DB 의 기본값과 같은지 |
| `20261229123001_memo_ask_message` | 질문과 답 `memo_ask_message` | 없음 |
| `20261229150000_memo_source` | 데이터베이스의 소스 `memo_source` | 없음 |
| `20261229150001_memo_property` | 소스의 속성 `memo_property` | 없음 |
| `20261229150002_memo_option` | 속성의 선택지 `memo_option` | 없음 |
| `20261229150003_memo_value` | 행의 값 `memo_value` | `user.id` 의 정렬 규칙이 DB 의 기본값과 같은지 |
| `20261229150004_memo_version_values` | `memo_version` 에 그때의 값 `property_values` | 없음 |
| `20261229160000_memo_view` | 데이터베이스의 보기 `memo_view` | 없음 |
| `20261229160001_memo_view_preference` | 사용자마다 고른 조건과 정렬 `memo_view_preference` | `user.id` 의 정렬 규칙이 DB 의 기본값과 같은지 |
| `20261229170000_memo_property_mirror` | 관계를 거꾸로 보이는 속성 `memo_property.mirror_of` | 없음 |
| `20261229180000_memo_schedule` | 리마인더와 반복 템플릿의 예약 | `user.id` 의 정렬 규칙이 DB 의 기본값과 같은지 |
| `20261229180001_memo_notification` | 받은 알림 | `user.id` 의 정렬 규칙이 DB 의 기본값과 같은지 |
| `20261229180002_memo_device` | 알림을 받을 기기 | `user.id` 의 정렬 규칙이 DB 의 기본값과 같은지 |
| `20261229190000_memo_key` | 잠긴 메모의 감싼 열쇠 | `user.id` 의 정렬 규칙이 DB 의 기본값과 같은지 |
| `20261229200000_memo_grant` | 페이지마다 함께 보는 사람과 역할 | `user.id` 의 정렬 규칙이 DB 의 기본값과 같은지 |
| `20261229200001_memo_invite` | 초대와 접근 요청 | `user.id` 의 정렬 규칙이 DB 의 기본값과 같은지 |
| `20261229210000_memo_thread` | 댓글과 수정 제안의 대화 | `user.id` 의 정렬 규칙이 DB 의 기본값과 같은지 |
| `20261229210001_memo_comment` | 댓글 | `user.id` 의 정렬 규칙이 DB 의 기본값과 같은지 |
| `20261229210002_memo_reaction` | 댓글의 반응 | `user.id` 의 정렬 규칙이 DB 의 기본값과 같은지 |
| `20261229210003_memo_page_state_notify` | 페이지마다 알림을 얼마나 받을지 `memo_page_state.notify` | 없음 |
| `20261229213000_memo_mention` | 본문에서 부른 사람 | 없음 |
| `20261230010000_memo_document_digest` | 목록에 보일 할 일과 첨부의 수 `memo_document.digest` | 없음 |
| `20261230010001_memo_ask_message_vectors` | 답의 출처를 벡터로 찾았는지 `memo_ask_message.used_vectors` | 없음 |
| `20261230020000_memo_automation` | 버튼과 자동화 | `user.id` 의 정렬 규칙이 DB 의 기본값과 같은지 |
| `20261230080000_memo_connection` | 메모와 다른 앱의 것을 잇는 `memo_connection` | 없음 |
| `20261230090000_memo_page_owner` | 페이지의 담당과 확인 `memo_page.owner_id`, `memo_page.verification` | `user.id` 의 정렬 규칙이 DB 의 기본값과 같은지 |
| `20261230100000_memo_page_view` | 배포한 페이지가 날마다 열린 수 `memo_page_view` | 없음 |
| `20261230105000_memo_ask_message_coverage` | 답이 메모를 얼마나 읽고 나왔는지 `memo_ask_message.coverage` | 없음 |
| `20261230120000_hub_ai_key_hint` | `ai_providers` 에 키의 끝 네 글자 `key_hint` 와 마지막으로 확인한 시각 `checked_at` | 없음 |
| `20261230120001_hub_ai_openai_session` | OpenAI 키로 한 대화의 제공자를 `codex` 에서 `openai` 로 바꾼다 | 없음 |
| `20261230120002_hub_ai_openai_key` | OpenAI 키의 제공자를 `codex` 에서 `openai` 로 바꾼다. ChatGPT 로그인은 `codex` 로 남는다 | 없음 |
| `20261230120003_trip_ai_key_moved` | `trip_ai_key` 를 `ai_providers` 로 옮긴 시각 `moved_at` | 없음 |
| `20261230120004_rbms_ai_credential_moved` | `rbms_ai_credential` 을 옮긴 시각 `moved_at` | 없음 |
| `20261230120005_rbms_ai_model` | 게임 계정이 고른 모델 `rbms_ai_model` | 없음 |
| `20261230120006_rbms_ai_model_chosen` | 지금까지 고른 모델을 `rbms_ai_model` 에 넣는다 | 없음 |
| `20261230154600_trip_drop_rate_limit` | 쓰지 않는 `trip_developer_api_rate_limit` 을 지운다. 1분 동안만 쓰던 수라 남길 것이 없다 | 앞의 이미지가 이 표를 쓰지 않는지 |
| `20261230220000_hub_ai_usage` | AI 를 쓴 횟수와 토큰을 사용자, 날, 쓴 곳마다 적는 `ai_usage` | `user.id` 의 정렬 규칙이 DB 의 기본값과 같은지 |
| `20261230220001_rbms_ai_usage_moved` | `rbms_ai_usage` 의 것을 `ai_usage` 에 넣는다. 이은 사용자가 없는 게임 계정의 것은 넣지 않는다 | 없음 |
| `20261230220002_trip_ai_usage_moved` | `trip_ai_usage` 의 것을 날마다 더해 `ai_usage` 에 넣는다 | 없음 |
| `20261230230000_hub_drop_spotify` | 쓰지 않는 `spotify_accounts`, `spotify_api_keys`, `spotify_widget_tokens` 를 지운다 | 백업이 있는지. 되돌릴 수 없다 |
| `20261230230001_hub_forget_spotify_accounts` | `account` 에서 Spotify 의 토큰을 담은 행을 지운다 | 위와 같다 |
| `20261230230002_hub_drop_weather` | 쓰지 않는 `weather_api_key`, `weather_api_log`, `weather_current`, `weather_short`, `weather_ultra` 를 지운다 | 위와 같다 |
| `20261231000000_hub_mail_upload_drop_copies` | `mail_uploads` 에서 `cloud_assets` 와 겹치는 열을 지운다 | 앞의 이미지가 이 열을 쓰지 않는지. 되돌릴 수 없다 |
| `20261231000001_hub_ai_attachment_drop_copies` | AI 첨부 표에서 `cloud_assets` 와 겹치는 열을 지운다 | 위와 같다 |
| `20261231000002_hub_image_drop_bucket` | `image_assets` 에서 버킷 이름을 지운다 | 위와 같다 |
| `20261231120000_hub_mail_account_saving` | `mail_accounts` 에 첨부의 자동 저장을 켠 시각과 넣을 폴더를 더한다 | 없음 |
| `20261231120001_hub_mail_attachment_asset` | `mail_attachments` 에 보관함의 파일과 남은 저장 횟수를 더한다 | 없음 |
| `20261231120002_hub_mail_save_for_admins` | 관리자의 메일 계정에 첨부의 자동 저장을 켠다. 사용자 요청 2026-12-31 | 없음 |
| `20261231170000_memo_device_apns` | `memo_device` 에 앱이 Apple 에서 받은 주소를 더한다 | 없음 |
| `20270101023000_hub_drop_unused_tables` | 읽는 코드가 없는 `follows`, `message_likes`, `message_bookmarks`, `ai_prompts`, `images` 를 지운다. 앞의 넷은 비어 있었고 `images` 의 그림은 `image_assets` 에 있다. 사용자 결정 2027-01-01 | 앞의 네 표에 행이 없는지. 앞의 이미지가 이 표를 쓰지 않는지와 백업은 직접 본다. 되돌릴 수 없다 |
| `20270101023001_hub_asset_drop_local_path` | 값이 있는 행이 없는 `cloud_assets.local_path` 를 지운다 | 값이 있는 행이 없는지 |
| `20270101023002_rbms_replay_drop_storage_key` | 값이 있는 행이 없는 `rbms_replay.storage_key` 를 지운다 | 값이 있는 행이 없는지 |

기준 파일에는 관리 API 와 trender 의 변경을 넣지 않았다. 운영 DB 에 아직 없는 것이라, 기준에 넣고 적용한 것으로 적으면 새 hub 가 없는 열을 찾는다. `verification` 을 고치는 파일까지 적용한 구조는 예전 `database/schema.sql` 과 같고 다른 것은 `verification` 뿐이다. 그 뒤의 파일은 앱을 합치면서 새로 더한 것이다.

### 파일을 더하는 규칙

1. 이름은 `<YYYYMMDDHHMMSS>_<앱>_<하는 일>.sql` 이다. 번호는 파일을 만든 UTC 시각이다. 앱은 `hub`, `memo`, `trender`, `luck`, `lazy`, `iidx`, `trip`, `rbms` 가운데 하나다. 앱을 더하면 `src/migration.rs` 의 시험에 있는 목록에도 더한다.
2. 번호 순서로 적용한다. 앞 번호가 나중에 합쳐져도 빠진 것은 적용된다. 그래서 앱의 파일은 다른 앱의 파일에 기대지 않는다.
3. 앱의 표를 처음 만드는 파일은 앱마다 하나이고 이름은 `..._<앱>_create.sql` 이다. 표의 이름은 `<앱>_` 로 시작한다. 다른 앱과 hub 의 표를 가리키는 외래 키를 만들지 않는다. hub 의 `user(id)` 만 예외다. 그 열은 정렬 규칙 없이 `varchar(36)` 으로 적어 `user.id` 와 같게 하고, 규칙이 같은지 보는 파일을 `database/checks` 에 둔다(`trender_create` 를 본뜬다). 글자로 견주는 키에는 정렬 규칙을 적는다.
4. 그 뒤의 변경은 파일 하나에 문장 하나다. MySQL 은 구조 변경을 되돌리지 못해서, 문장이 둘이면 앞의 것만 남을 수 있다. 같은 표의 변경은 `ALTER TABLE` 하나에 모은다.
5. 직전 이미지에서도 돌아가는 변경만 한다. 배포할 때 옛 서버가 도는 동안 적용하고, 되돌려도 구조는 되돌리지 않는다. 열은 먼저 더하고, 쓰지 않게 된 열은 다음 배포에서 지운다.
6. 적용한 파일은 고치거나 지우지 않는다. 내용이 달라지면 `/hub migrate` 가 거절한다.
7. 자료를 먼저 정리해야 하는 변경은 `database/checks` 에 같은 이름의 파일을 둔다. `SELECT` 하나이고, 문제 하나마다 설명 한 줄을 글자 열 하나로 돌려준다. `/hub migrate` 가 적용하기 전에 실행한다. 새 표, 그리고 `ALTER TABLE` 이 더하는 열, 색인, 제약이 이미 있는지는 따로 적지 않아도 확인한다.

이름, 번호, 표의 접두사, 문장 수는 `cargo test` 가 확인한다.

### 로컬과 CI

`compose.yml` 의 MySQL 은 운영과 같은 `innodb-native-foreign-keys = ON` 과 UTC 로 돈다. 앞의 것이 없으면 MySQL 9.7.4 가 두 길로 닿는 `ON DELETE CASCADE` 에서 행을 일부 남긴다. 다른 방법으로 MySQL 을 띄워 시험할 때도 두 값을 준다. 처음 뜰 때 `database/migrations` 의 파일을 이름 순서로 실행해 `hub_schema` 를 만든다. `sqlx::query!` 를 컴파일할 때 이 DB 와 대조한다. 파일을 더했으면 다시 만든다.

```bash
docker compose up -d --wait --force-recreate mysql
```

포트는 `HUB_MYSQL_PORT` 로 바꾼다. 함께 작업할 때는 저마다 다른 포트와 `docker compose -p <이름>` 을 쓰고 셸의 `DATABASE_URL` 로 자기 DB 를 가리킨다. 이 값이 `.cargo/config.toml` 보다 우선한다.

DB 를 쓰는 `cargo test` 와 `tools/compare` 는 `/hub migrate` 와 같은 코드로 표를 만든다. `tools/compare` 는 빌드한 실행 파일을 부르므로 파일을 더한 뒤 `cargo build` 를 먼저 한다. `hub_schema` 에는 `hub_migration` 이 없으므로 서버를 직접 띄울 때는 다른 DB 를 만들어 `migrate` 를 실행한다.

비밀번호를 확인하는 시험은 `src/heavy.rs` 의 두 자리를 함께 쓰고 3초까지만 기다린다. 컴퓨터가 아주 바쁘면 `routes::iidx::auth` 의 시험이 503 으로 실패할 수 있다. 그 시험만 다시 돌려 보고, GitHub 에서도 실패하면 시험에서만 더 오래 기다리게 한다.

### 이미 표가 있는 DB

1. 백업한다.
2. 구조가 기준과 같은지 본다. 로컬 MySQL 에 빈 DB 를 만들어 기준 파일만 넣고, 두 쪽에서 `mysql --default-character-set=utf8mb4` 로 `database/structure.sql` 을 실행해 `diff` 한다. 기본값 앞의 `_utf8mb4` 와 `_latin1` 은 표를 만든 접속의 문자 집합일 뿐이고 동작은 같다. 메일 검색에 쓰는 `ft_mail_messages_subject_body` 색인이 있는지도 여기서 드러난다. 다른 것이 있으면 이유를 알기 전에는 다음으로 가지 않는다.
3. 기준을 적는다. 기록 표와 한 줄만 생긴다. 이 명령은 표의 이름만 확인하므로 2번을 건너뛰지 않는다. 그 뒤의 변경을 손으로 넣어 둔 DB 라면 4번이 무엇이 이미 있는지 알려 준다.

    ```bash
    /hub migrate --baseline 20261226000000
    ```

4. `/hub migrate --check` 로 정리할 것을 찾아 정리한다. 이름이 겹친 태그와 카테고리는 남길 항목을 정해 합친다. 태그는 `post_tags.tagId` 와 `post_drafts.tag_ids` 를, 카테고리는 `posts.categoryId` 와 `post_drafts.category_id` 를 남길 id 로 바꾼 뒤 나머지를 지운다.
5. `/hub migrate` 를 실행한다.

### 실패했을 때

구조를 바꾸는 문장은 그 표를 쓰는 트랜잭션이 끝나기를 3초까지 기다린다. 기다리는 동안 그 표를 쓰는 다른 요청도 모두 줄을 서므로 짧게 끊고, 5초 쉬었다가 모두 열 번까지 다시 해 본다.

바뀐 것이 없는 실패는 기록을 남기지 않는다. 문장이 하나인 파일을 DB 가 거절했거나, 표를 만드는 파일이 표를 하나도 만들지 못한 때다. 원인을 고치고 다시 실행하면 된다.

그 밖의 실패(실행 중에 끊김, 표를 일부만 만듦)는 `hub_migration` 에 `success = 0` 으로 남고, 이 행이 있으면 다음 실행을 거절한다. `SHOW CREATE TABLE` 로 그 파일이 한 일을 확인하고 셋 가운데 하나를 한다. 이미 있던 표와 열은 지우지 않는다.

| 상태 | 할 일 |
| --- | --- |
| 모두 적용됐다 | `UPDATE hub_migration SET success = 1 WHERE version = <번호>` |
| 하나도 적용되지 않았다 | `DELETE FROM hub_migration WHERE version = <번호> AND success = 0` |
| 일부만 적용됐다 | 파일의 남은 문장을 직접 실행한 뒤 `success` 를 1 로 고친다 |

그다음 `/hub migrate` 를 다시 실행한다.

## 2. 접속 풀

풀을 나눠 한 앱의 느린 조회가 다른 앱과 로그인을 막지 않게 한다. `src/database.rs` 에 있다.

| 풀 | 쓰는 곳 | 접속 | 조회 제한 | 접속을 기다리는 시간 |
| --- | --- | ---: | ---: | ---: |
| `AppState::database` | hub 의 모든 기능, 로그인, 기록 | 12 | 10초 | 5초 |
| `app_databases.rbms` | rbms | 6 | 4초 | 3초 |
| `app_databases.trip` | trip | 5 | 5초 | 3초 |
| `app_databases.iidx` | iidx | 4 | 5초 | 3초 |
| `app_databases.memo` | 메모(`docs/memory/memo/`). 앱은 아니지만 느린 조회가 로그인을 막지 않게 나눴다 | 6 | 5초 | 3초 |
| `app_databases.small` | lazy, luck | 2 | 5초 | 3초 |
| `app_databases.jobs` | 정기 작업, trip 의 그림 지우기(한 번에 하나) | 3 | 120초 | 30초 |

- **합이 38개인 이유.** 같은 MySQL 에 시험 hub 가 함께 붙어도 76개다. 접속 상한을 기본값(151)보다 낮춘 MySQL 에서도 다른 앱, 백업, 사람이 쓸 자리가 남게 했다. 접속은 쓸 때 열리고 10분 동안 쓰지 않으면 닫히므로 평소에는 이보다 적다. 가벼운 조회를 한 접속은 MySQL 의 메모리를 약 0.1MB 썼다(로컬 9.7.4 에서 접속 32개로 잰 값). 앱을 옮긴 뒤 부하 시험으로 다시 정한다. 풀을 늘릴 때는 합을 함께 본다.
- **rbms 의 조회 제한이 4초인 이유.** 게임이 5초에 끊고 다시 보낸다. 그 전에 끝나야 재시도가 접속을 쌓지 않는다.
- 앱의 핸들러는 `State<MySqlPool>` 을 쓰지 않는다. hub 의 풀을 받는다. 앱의 구조체는 `Services` 로 자기 풀을 받는다(`docs/memory/apps.md`).
- 정기 작업은 `jobs` 를 쓴다. 도는 작업마다 한 번에 하나만 돌게 하는 접속(`GET_LOCK`)이 풀 밖에 하나씩 더 있다. 풀 안에 두면 함께 도는 작업이 서로의 접속을 기다릴 수 있다. 자세한 것은 `docs/memory/jobs.md` 에 있다.

### 시간 제한

접속할 때 `max_execution_time` 과 `innodb_lock_wait_timeout` 을 정한다.

- 조회 제한은 읽기만 하는 `SELECT` 에 걸린다. 손님이 떠나 버린 조회도 이때 끝나 접속이 돌아온다. 제한이 없으면 조회가 끝날 때까지 접속을 쓸 수 없다. 넘으면 오류 3024 이고 응답은 500 이다.
- 쓰기와 `SELECT … FOR UPDATE` 는 잠금을 5초까지 기다린다(MySQL 의 기본값은 50초). 넘으면 오류 1205 다.
- 여러 문장으로 된 쓰기는 `error::retry_locked` 로 감싼다. 교착(1213)은 모두 다섯 번, 잠금 대기(1205)는 모두 두 번까지 해 본다. 잠금 대기는 한 번에 5초씩 접속을 잡으므로 적게 한다. 1205 는 마지막 문장만 되돌리므로 감싸는 함수 안에서 트랜잭션을 시작해야 한다. 외부 요청은 이 함수 안에 넣지 않는다. 문장 하나짜리 쓰기라도 같은 행을 더하고 지우는 요청이 함께 올 수 있으면 감싼다. `INSERT … ON DUPLICATE KEY UPDATE` 는 지우는 문장과 교착이 난다(trender 의 북마크에서 있었다).
- 메일을 저장하는 동안에는 그 계정의 행이 잠긴다. 지난 메일은 50통씩 나눠 저장하고, 동기화의 시작과 끝은 잠금을 두 번까지 기다린다. 많은 행을 한 트랜잭션에서 쓰는 기능을 더할 때도 이렇게 나눈다.
- 접속을 잡은 채 외부 요청이나 무거운 계산을 기다리지 않는다.
