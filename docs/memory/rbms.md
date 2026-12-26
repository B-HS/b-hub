# rbms: 리듬 게임의 서버

작성: 2026-12-26. 배포된 게임과 그 웹 화면이 쓰는 서버다. 원본은 Next.js 의 route 이고 기준 커밋은 5404662 다. 앱을 두는 공통 규칙은 `apps.md` 에 있다. 여기에는 rbms 만의 규칙과, 여러 사람이 나눠 만들 때의 자리를 적는다.

## 1. 게임과의 약속

어기면 이미 배포된 게임이 로그인을 잃거나 기록을 버린다.

- **401 은 토큰이 확실히 없을 때만 준다.** 게임은 `GET /auth/me` 에서 401 을 한 번 받으면 토큰을 지운다. 오래된 버전은 403 에도 지운다. DB 오류, 접속 부족, 꺼진 앱은 모두 5xx 다.
- **서버의 잘못은 5xx 다.** 400, 403, 404, 409, 413, 422 를 받은 기록은 거절된 것으로 저장되고 저절로 다시 오지 않는다. 막을 때는 503 이다.
- 성공한 답에는 봉투가 없다. `/fe` 아래만 `{ success, data }` 로 감싼다.
- 정수에 소수점을 붙이지 않는다. 실수로 계산한 수를 내보낼 때는 `#[serde(serialize_with = "serialize_plain")]`(`src/rbms/number.rs`)을 붙인다.
- 시각은 정수 밀리초다. ISO 글자를 쓰지 않는다.
- 요청 한도를 원본보다 낮추지 않는다. 게임이 기록을 보내는 간격이 이 값에 맞춰져 있다.
- `/version` 의 `commit` 은 hub 의 커밋이 아니라 `RBMS_RULES_VERSION` 이다. 바뀌면 게임이 거절된 기록을 모두 다시 보낸다.
- 대전 입장권은 `contract/rbms/match/ticket.json` 과 글자까지 같다. 설정이 없으면 로그인보다 먼저 503 을 준다.

`contract/rbms` 는 게임 저장소의 `contract/` 를 그대로 복사한 것이다. 정본은 게임 쪽이다. 여기서 고치지 않는다.

## 2. 파일과 맡은 묶음

묶음마다 자기 파일만 고친다. 모듈과 라우터는 모두 연결돼 있어 `src/rbms/mod.rs` 와 `src/routes/rbms/mod.rs` 를 고치지 않아도 된다. 파일이 커지면 같은 이름의 폴더로 바꾼다.

| 묶음 | `src/rbms` | `src/routes/rbms` |
| --- | --- | --- |
| 뼈대 | `mod`, `config`, `error`, `extract`, `limits`, `number`, `origin`, `response`, `site`, `testing` | `mod`, `system` |
| S1 계정, 입장권 | `account/`, `player`, `ticket` | `account`, `link` |
| S2 곡, 점수, 리플레이 | `chart`, `score`, `replay`, `rival`, `setting`, `build` | `play` |
| S3 난이도표, 레이팅 | `table`, `rating` | `table` |
| S4 코스, 단위 | `course`, `dan` | `course` |
| S5, S6 순수 계산 | `analysis/`, `synthesis/` | 없음 |
| S7 AI 공통 | `ai/` 의 나머지 | `ai` |
| S11a 기록으로 만드는 AI 기능 | `ai/record/`, `ai/table_progress` | `ai_record` |
| S11b 판으로 만드는 AI 기능 | `ai/play/`, `ai/weakness_profile` | `ai_play` |
| S8 폴더 | `folder` | `folder` |
| S9 추적, 곡 패턴 | `trace` | `trace` |
| S10 공개 조회, 대시보드 | `browse`, `dashboard` | `browse`, `dashboard` |
| S12 훈련곡 | `training` | `training` |

뼈대, S1, S5, S6, S7 은 만들었다. 나머지는 자리만 있다.

- 경로는 전체를 글자로 적는다. 비교 도구가 글자로 읽는다. 같은 자리의 매개변수는 이름이 같아야 서버가 시작한다: `{hash}`, `{playerId}`, `{courseHash}`, `{tableId}`, `{folderId}`, `{scoreId}`, `{id}`.
- 표의 이름에서 게임 계정의 id 는 `account_id` 이고 `user_id` 는 hub 사용자의 id 다. 섞으면 외래 키가 없는 표는 조용히 틀린다.

### 묶음이 서로 부르는 함수

모양을 먼저 정했다. 아직 쓰지 않은 것은 503(`RbmsError::unwritten`)을 돌려준다. 실력 수치와 단위만은 빈 값을 돌려준다. 기록이 없는 사람의 답과 같아서 `/auth/me` 를 먼저 시험할 수 있다. **S3 과 S4 를 끝내기 전에 앱을 켜면 모두의 수치가 0 으로 보인다.**

| 함수 | 만드는 묶음 | 쓰는 묶음 |
| --- | --- | --- |
| `Rbms::rank_points_of`, `rank_points` | S3 | S1, S2, S8, S10 |
| `Rbms::displayed_dans` | S4 | S1, S2, S10 |
| `Rbms::tables`, `bundled_table`, `table_text` | S3 | S2, S4, S8, S10, S11 |
| `Rbms::find_chart`, `is_blocked`, `ChartHashes::of` | S2 | S3, S9, S12 |
| `Rbms::create_folder`, `add_to_folder` | S8 | S11, S12 |
| `Rbms::profile`, `PlayerProfile::new` | S1 | S2 |
| `rbms.ai.interpret`, `last_interpretation`, `credentials` | S7 | S11, S12 |
| `Rbms::level_summary`, `chart_tags`, `level_label` | S11a | S11b, S12 |
| `Rbms::weakness_profile`, `measure_weaknesses`, `profile_digest` | S11b | S11a, S12 |

`Tables` 와 `Ratings` 는 메모리에 두는 사본의 자리다. `Rbms` 의 필드로 이미 있다. 코스와 난이도표의 파일은 `assets/rbms` 에 있고 `table.rs` 와 `course.rs` 의 상수로 읽는다.

## 3. 핸들러를 쓰는 방법

- 핸들러는 `rbms::Result` 를 돌려준다. `RbmsError` 의 코드와 문구는 원본과 같고, 밖으로 나가는 `details` 는 `field`, `reason`, `provider`, `request_id`, `retry_after_seconds` 뿐이다. DB 오류는 번호만 기록한다. MySQL 의 문장에 보낸 값이 섞일 수 있기 때문이다.
- 본문은 `RbmsJson`, 쿼리는 `RbmsQuery`, 경로는 `RbmsPath` 로 읽는다. 틀린 칸의 이름은 원본처럼 `events.3.time_us` 로 나간다. **한도를 본문보다 먼저 세야 하면** `Request` 를 받아 `limits.count` 다음에 `read_json` 을 부른다.
- 본문의 상한은 `limits::body` 에 있다. 라우트에 `DefaultBodyLimit::max` 로 붙인다.
- 한도는 `Limit` 의 이름으로 센다. 로그인하지 않은 조회는 `count_visitor` 로 센다. 화면의 서버가 주소 없이 보낸 요청은 세지 않는다.
- 답은 따로 정하지 않으면 `private, no-store` 다. 공개 캐시를 허용할 주소만 머리글을 직접 붙인다.

| 추출기 | 받는 것 | 원본 |
| --- | --- | --- |
| `GameToken` | 게임의 토큰만 | `withApiToken` |
| `SiteAccount` | 웹 세션의 게임 계정. 없으면 401, hub 로 로그인했지만 게임 계정이 없으면 409 `GAME_ACCOUNT_REQUIRED` | `withSession` |
| `Player` | 토큰이 있으면 토큰만, 없으면 웹 세션 | `withBearerOrSession` |
| `AdminSession` | hub 로 로그인한 관리자 | `withAdmin` |
| `AdminToken` | hub 가 만든 API 토큰의 주인이 관리자일 때 | `withAdminBearer` |

게임의 토큰과 게임 비밀번호로 만든 웹 세션으로는 관리자가 될 수 없다. 연결된 hub 사용자가 관리자여도 같다.

쿠키로 하는 쓰기는 `Origin` 이 `RBMS_PUBLIC_URL` 과 정확히 같아야 한다. 토큰을 함께 보내도 같다. 라우터와 추출기가 확인하므로 핸들러에서 할 일이 없다. 쿠키 없이 토큰만 있거나, 쿠키와 `Origin` 이 모두 없는 요청은 게임이므로 보지 않는다. 쿠키가 없어도 화면에서만 와야 하는 주소(로그인, 가입)는 `require_own_page` 를 부른다. `RBMS_PUBLIC_URL` 이 비면 `src/site.rs` 의 주소를 쓴다.

## 4. 계정과 로그인

| 주소 | 하는 일 |
| --- | --- |
| `POST /auth/register`, `POST /auth/login` | 게임. 토큰을 준다. 쿠키는 주지 않는다 |
| `GET /auth/me`, `DELETE /auth/token/current` | 게임 |
| `POST /fe/auth/register`, `POST /fe/auth/login` | 웹. 게임 아이디와 비밀번호로 세션을 만든다 |
| `GET /auth/start`, `GET /auth/callback` | hub 의 GitHub 와 Google 로그인. 게임 계정이 없으면 `/connect` 로 보낸다 |
| `GET /auth/get-session`, `POST /auth/sign-out` | 웹의 두 가지 로그인이 함께 쓴다 |
| `GET /fe/account` | 지금 누구로 로그인했는지와 게임 계정 |
| `POST /fe/account/link`, `POST /fe/account` | hub 사용자에게 게임 계정을 잇거나 새로 만든다 |
| `PUT /fe/account/password`, `DELETE /fe/account/link` | 하루 안에 hub 로 로그인했을 때만 된다. 아니면 403 `SESSION_NOT_FRESH` |

- 웹 세션은 두 가지이고 쿠키는 `__Host-rbms.session` 하나다. 게임 비밀번호로 만든 것과 hub 로 로그인한 것이 모두 공용 표 `site_session` 에 있다. 공통 규칙은 `apps.md` 9절, rbms 가 채우는 부분은 `src/rbms/site.rs` 다.
- 비밀번호로 새로 로그인하면 그 브라우저의 앞 세션이 끝난다.
- 이은 hub 사용자가 정지되면 웹의 비밀번호 로그인은 403 이고 이미 있던 비밀번호 세션은 없는 것으로 본다. 게임의 로그인과 토큰은 정지를 보지 않는다.
- 비밀번호 계산은 오래 걸린다. 확인한 뒤에 토큰이나 세션을 만들 때는 `Accounts::hold` 로 그 비밀번호가 아직 그대로인지 다시 본다. 비밀번호를 바꾸거나 비우는 쪽은 계정의 행을 먼저 고치고 나서 로그인을 끊는다. 이 순서를 지킨다.
- 잇는 증거는 게임 비밀번호 하나다. 토큰과 이메일은 근거가 아니다. 이메일은 아무도 확인하지 않았다.
- 비밀번호를 바꾸면 그 계정의 토큰과 웹 세션이 모두 끝난다. `revoke_others: false` 를 보내면 남는다.
- 아이디가 `[A-Za-z0-9_-]{1,64}` 가 아니면 DB 를 찾지 않고 해시만 한 번 계산한 뒤 401 이다. DB 의 비교는 악센트와 전각을 무시한다.
- 웹에서 틀린 비밀번호는 계정과 주소의 짝마다 한 시간에 20번, 계정 전체로 200번까지다(`details.reason` 이 `account_attempts`, 기다릴 시간은 `Retry-After`). 맞은 것은 세지 않는다. 게임의 로그인에는 걸지 않는다. 걸면 남이 게임을 막을 수 있다.
- 비밀번호 계산은 웹이 `Lane::Page`, 게임이 `Lane::Password` 를 쓴다. 웹의 요청이 몰려도 게임이 기다리지 않는다.

관리자가 연결을 바로잡는 명령이다. 두 계정의 이름을 보이고 확인을 받는다.

```bash
/hub rbms-account link <게임 아이디> <hub 사용자 id>   # 아무에게도 연결되지 않은 계정을 잇는다. 비밀번호를 비우고 웹의 비밀번호 로그인을 끊는다. 게임의 토큰은 둔다
/hub rbms-account move <게임 아이디> <hub 사용자 id>   # 남에게 연결된 것을 옮긴다. 비밀번호와 AI 키를 지우고 모든 로그인을 끊는다
```

둘 다 새 비밀번호는 이어진 사용자가 웹에서 정한다. `move` 뒤에는 AI 키도 새 사용자가 자기 것을 등록한다. 옮기는 동안 확인 중이던 키는 저장하지 않고 401 을 준다. `/hub revoke-access` 는 이은 게임 계정의 비밀번호, 웹 로그인, 토큰도 함께 끝낸다. hub 사용자를 지우면 게임 계정은 남고 웹의 비밀번호 로그인만 끝난다.

## 5. 원본과 일부러 다르게 한 것

| 것 | 이유 |
| --- | --- |
| 스키마 오류의 `reason` 이 영어 문장 대신 `too_long` 같은 이름 | 게임은 보여 주기만 한다 |
| 칸이 둘 이상 틀리면 `field` 가 원본과 다를 수 있다 | 원본은 스키마의 순서, 여기는 형식이 틀린 칸이 먼저다 |
| 429 와 503 에 `Retry-After` 추가 | 게임은 읽지 않는다 |
| 없는 주소와 틀린 메서드에도 오류 봉투 | 상태는 같다. 원본은 본문이 없다 |
| 로그인과 가입이 `application/json` 만 받는다 | 게임은 늘 이 형식으로 보낸다 |
| 웹 세션이 30일 대신 7일이고 쓰는 동안 늘어난다 | 다른 사이트와 같게 한다 |
| 토큰 없는 큰 본문은 413 대신 401 | 게임에서는 생기지 않는다 |
| 공급자의 답에 짝이 없는 서로게이트(반쪽만 있는 이모지)가 있으면 U+FFFD 로 바꿔 읽는다 | 원본은 깨진 글자를 그대로 둔다. UTF-8 로는 담을 수 없다. 나머지 답과 토큰 수는 그대로 쓴다 |

## 6. AI

플레이어가 자기 키를 등록해 쓴다. 공급자는 Anthropic, OpenAI, Ollama 이고 hub 의 `src/ai` 와는 관계가 없다. 요청 본문은 원본과 글자까지 같다.

### 6.1 공통으로 되어 있는 것

| 파일(`src/rbms/ai`) | 하는 일 |
| --- | --- |
| `provider/` | 공급자 셋의 요청과 답. 실패를 열 가지로 나눈다. 키를 확인하고 모델을 부르는 일은 15초, 답은 240초까지 기다린다. 다시 시도하지 않고, 다른 주소로 보내는 답은 따라가지 않는다 |
| `shape.rs` | 답의 형식. 공급자에게 보내는 JSON Schema 를 만들고, 받은 답을 같은 것으로 검사한다 |
| `secret_box.rs` | 키의 암호화. 원본과 서로 읽을 수 있다. 게임 계정의 id 와 공급자에 묶여 있어 id 를 바꾸면 풀리지 않는다 |
| `credential.rs`, `setting.rs`, `usage.rs` | 키, 한도와 설정, 하루 횟수와 토큰, 진행 중인 자리. 날짜는 UTC 다 |
| `feature.rs` | 실행기. 저장된 답을 찾고, 부르고, 저장한다 |
| `prompt.rs` | 지시문의 공통 문장, 답의 글자 다듬기, 화면의 언어 |

- 답을 부르는 순서: 키와 모델을 고른다 → 같은 입력의 저장된 답이 있으면 그것을 준다 → 월 토큰, 동시에 도는 수, 하루 횟수 순으로 한도를 본다 → 부른다 → 토큰을 세고 자리를 돌려준다 → 검사하고 저장한다. 실패는 저장하지 않는다.
- 부르기 시작한 답은 사람이 떠나도 끝까지 받아 저장한다. 키의 등록과 확인, 모델 목록도 같다. 서버가 끝나면 끊기고, 그때 잡은 자리는 5분 뒤에 풀린다.
- 입력의 해시는 원본과 같다. 원본이 저장한 답도 지금 결과로 보인다. digest 의 칸 이름과 값이 원본과 같아야 한다. 칸의 순서는 해시에 들지 않지만 공급자에게 보내는 글자에는 들어간다.
- 키를 감싸는 서버의 키를 바꾸려면 `RBMS_AI_CREDENTIAL_KEKS` 에 새 버전을 더하고 `RBMS_AI_CREDENTIAL_KEK_CURRENT` 를 바꾼다. 저장된 키는 다음에 쓸 때 새 것으로 다시 감싼다. `kek_version` 이 옛 버전인 행이 없어진 뒤에 옛 버전을 뺀다.

### 6.2 기능을 만드는 방법

기능 하나가 파일 하나다. 폴더의 `mod.rs` 에 모듈을 적고 계산은 `impl Rbms` 의 함수로 둔다.

| 묶음 | 폴더 | 기능 |
| --- | --- | --- |
| S11a | `src/rbms/ai/record/` | `recommend`, `practice_folder`, `goal`, `weekly`, `record_query` |
| S11b | `src/rbms/ai/play/` | `report`, `coach`, `compare`, `judge_habit`, `gauge_advice` |
| S12 | `src/rbms/training.rs` | 훈련 계획 |

상대의 폴더는 쓰지 않는다. 함께 쓰는 것은 `table_progress.rs`(S11a)와 `weakness_profile.rs`(S11b) 둘이다. 함수의 모양은 정해져 있고 쓰기 전까지 503 을 준다. 모양을 바꿔야 하면 상대 묶음도 고쳐야 한다.

```rust
/// 답의 형식과 그것을 담는 타입. 칸의 이름과 순서가 같아야 한다.
#[derive(Serialize, Deserialize)]
struct Recommendation {
    summary: String,
    picks: Vec<Pick>,
}

impl Output for Recommendation {
    const SHAPE: Shape = Shape::Object(&[("summary", Shape::Text), ("picks", Shape::List(&PICK))]);
}

fn feature(language: Language) -> Feature {
    Feature {
        name: "recommend",
        analysis_version: 1,
        prompt_version: 3,
        system: prompt(language),
        schema_name: "chart_recommendations",
        max_output_tokens: 8000,
        effort: Some(Effort::Low),
    }
}

let subject = Subject { account_id: &account.id, key: &subject_key };
// GET: 저장된 마지막 답. 공급자를 부르지 않는다. 입력이 달라졌으면 is_current 가 false 다.
let ai: Option<Interpretation<Recommendation>> = self.ai.last_interpretation(&feature, subject, &digest).await?;
// POST: 같은 입력의 답이 없을 때만 부른다. 마지막 인자는 답을 거른다. None 이면 502 AI_OUTPUT_INVALID 이고 저장하지 않는다.
let ai = self.ai.interpret(&feature, subject, &digest, move |output| refine(output, &keys)).await?;
```

- 해석할 기록이 모자라면 부르기 전에 `Err(not_enough_data("traced_plays"))` 를 돌려준다. 모자란 것의 이름은 로그에만 남는다.
- `digest` 는 `serde_json::Value` 다. 구조체를 `to_value` 로 바꾸면 칸의 순서가 남는다. 원본에서 `undefined` 인 칸은 빼고 `null` 인 칸은 넣는다.
- `Shape` 에는 원본의 기능이 쓰는 것만 있다. `Line(n)` 은 zod 의 `trim().max(n)`, `Filled(item, n)` 은 `min(1).max(n)` 이다. 비어도 되는 칸은 없다. 세 공급자가 함께 받는 형식이 아니기 때문이다.
- 언어는 핸들러에서 추출기 `Language` 로 받는다. 쿠키 `NEXT_LOCALE`, `Accept-Language`, 한국어 순서다. 언어를 주소로 나눈 화면은 요청에 `Accept-Language` 를 직접 적어야 한다.
- 한도는 답을 읽을 때 `Limit::AiFeature`, 부를 때 `Limit::AiFeatureRun` 이고 열쇠는 계정의 id 와 기능의 이름이다. 목표와 폴더를 저장하는 주소는 원본대로 `AiSettingWrite` 와 `FolderWrite` 를 쓴다. 본문의 상한은 `limits::body` 의 `AI`, `AI_RECORD_QUERY`, `AI_PRACTICE_FOLDER` 다.
- 시험은 `ai::testing::AiServer` 로 한다. `register` 로 키를 넣고 `stand_in.reply_with` 로 공급자의 답을 정한다. 기능마다 `assert_original::<Recommendation>(&feature(language), language)` 로 지시문, 형식, 버전, 해시를 원본과 견준다. 11개 기능의 세 언어가 모두 `tools/compare/golden/rbms/ai-feature.json` 에 있다.

## 7. 시험

`rbms::testing::GameServer` 가 앱을 켠 서버와 계정 셋(`src/rbms/seed.sql`)을 준비한다.

```rust
let server = GameServer::start("이름").await;
let answer = server.send(&Request::get("/auth/me").token(OWNER_TOKEN)).await;
let answer = server.send(&Request::post("/fe/tokens").session("hub-owner").on_page().json(body)).await;
```

`hub-owner`, `hub-owner-stale`(로그인한 지 이틀), `hub-admin`, `hub-other`(게임 계정이 없다)는 hub 로 로그인한 세션의 쿠키이고, 같은 글자가 hub 의 API 토큰이기도 하다. 게임 비밀번호로 만든 세션은 `server.sign_in("rbms-user-owner")` 로 얻는다.

원본의 함수에서 뽑은 결과는 `tools/compare/golden/rbms` 에 있다. 정의는 `tools/compare/src/apps/rbms` 의 `account-golden.ts` 와 `ai-golden.ts` 이고 `tools/compare` 에서 `bun run golden rbms` 로 다시 뽑는다.
