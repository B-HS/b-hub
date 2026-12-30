# trip 의 AI

작성: 2026-12-26. 여행에 관해 묻고, 일정을 바꾸는 제안을 받아 적용하는 기능이다. 사용자가 저장한 자기 API 키로 부르므로 **부를 때마다 사용자의 요금이 나간다.** 코드는 `src/trip/ai` 와 `src/routes/trip/ai` 에 있다. 키는 hub 의 `ai_providers` 한 표에 있고 콘솔, 메일, 메모, R-BMS 와 함께 쓴다(`src/ai/key.rs`, 사용자 결정 2026-12-30). 대화와 대기열은 trip 의 것이다.

## 1. 주소

| 주소 | 권한 | 답 |
| --- | --- | --- |
| `GET /ai/keys` | 로그인 | `[{ provider, hint }]` |
| `PUT /ai/keys/{provider}` | 로그인 | `{ key }` 를 받아 `{ provider, hint }`. 모델 목록을 물어 맞는 키인지 먼저 본다. 틀리면 저장하지 않고 403 `AI_KEY_REJECTED` 다 |
| `DELETE /ai/keys/{provider}` | 로그인 | `{ provider }` |
| `GET /ai/models?provider=&refresh=1` | 로그인 | 그 키로 쓸 수 있는 모델. 키마다 10분 기억한다 |
| `POST /ai/jobs` | 여행 보기 | 질문을 넣고 바로 답한다. `{ jobId, conversationId, messageId }` |
| `POST /ai/jobs/{id}/retry` | 본인, 여행 보기 | 완전히 실패한 작업만 다시 줄 세운다 |
| `GET /ai/conversations/{id}` | 본인 | 최근 메시지와 작업 100개, 제안 |
| `POST /ai/proposals/{id}/decision` | 본인, 여행 편집 | `{ decision: "approve" \| "reject" }` |
| `POST /ai/proposals/{id}/apply` | 본인, 여행 편집 | 승인한 제안을 일정에 쓴다 |

남의 대화, 작업, 제안은 여행의 주인에게도 404 다.

## 2. 키

- 키는 `AI_ENCRYPTION_KEY` 로 잠근다. 값이 없으면 trip 의 나머지는 그대로 돌고, 키가 필요한 일만 503 `AI_NOT_CONFIGURED` 다.
- 키를 지우거나 바꾸면 다른 앱에서도 같다. ChatGPT 로그인(`codex`)은 이 목록에 나오지 않는다.
- 예전에 `trip_ai_key` 에 저장한 키는 서버가 시작할 때 `ai_providers` 로 옮기고 `moved_at` 을 적는다(`hand_over_ai_keys`). 같은 제공자의 키가 이미 있으면 그것을 두고, 한 번 옮긴 것은 다시 옮기지 않으므로 지운 키가 되살아나지 않는다. 행은 지우지 않는다.
- `TRIP_APP_ENCRYPTION_KEY`(base64 32바이트)는 그 옛 행을 읽는 데만 쓴다. `moved_at` 이 빈 행이 없어질 때까지 둔다. 형식이 틀리면 시작할 때 변수의 이름을 담은 경고가 로그에 한 번 남는다. 값은 적지 않는다.
- 키와 제공자가 준 문장은 답에도 로그에도 남기지 않는다. 제공자는 오류에 키와 질문의 일부를 되풀이한다. 로그에는 제공자의 이름과 상태만 있다.

## 3. 대기열

작업 하나가 두 표에 있다. `trip_ai_dispatch` 는 언제 실행할지, `trip_ai_job` 은 화면에 보일 상태다. 질문을 저장하는 트랜잭션이 둘을 함께 만들고, 답한 뒤에 `Background` 로 실행한다.

1. **맡기.** 대기열 행, 작업 행 순서로 잠근다. `queued`, 때가 된 `failed`, 임대가 끝난 `sending` 만 맡고 10분의 임대를 적는다. 서버가 여럿이어도 한 작업은 한 번만 부른다.
2. **부르기.** 트랜잭션 밖에서 300초까지 기다린다. 제공자를 다시 부르지 않는다.
3. **저장.** 임대가 아직 자기 것일 때만 답, 사용량, 제안, 완료를 한 번에 적는다. 임대를 잃었으면 아무것도 적지 않는다.
4. **실패.** 답을 받은 뒤의 실패면 사용량은 적는다. 60초 뒤에 다시 할 수 있고 횟수는 아래와 같다.

| 이유 | 모두 몇 번 |
| --- | ---: |
| 키가 없거나 거절됨, 없는 모델, 설정 없음, 여행에서 빠짐 | 1 |
| 빈 답, 제공자가 질문을 거절, 읽을 수 없는 제안 | 2 |
| 제공자의 장애, 시간 초과, 서버의 오류 | 4 |

- 서버 하나가 동시에 두 개를 실행한다. 넘은 것과 다시 할 것은 정기 작업이 맡는다. **정기 작업이 돌지 않으면 실패한 작업이 다시 실행되지 않고 화면은 계속 기다린다.**
- 정기 작업(`run_waiting_ai_jobs`)은 때가 된 것을 20개까지 `Background` 에 맡기고 답을 기다리지 않고 끝난다. 기다리면 같은 작업의 다음 실행이 건너뛰어져, 긴 답 하나가 나머지를 막는다. 결과의 `waiting` 은 때가 된 작업의 수이고, 실제로 어떻게 끝났는지는 두 표에 있다. 빈 자리가 없던 작업은 다음 실행이 다시 맡는다.
- 끝내라는 신호를 받으면(`Background::is_closing`) 새 작업을 맡지 않는다. 실행 중인 것은 45초까지 기다린다. 그보다 오래 걸리는 답은 잃고, 임대가 끝난 뒤 다시 불러 요금이 두 번 나간다. 배포하기 전에 실행 중인 것이 있는지 본다.

    ```sql
    SELECT COUNT(*) FROM trip_ai_dispatch WHERE status = 'sending' AND lease_expires_at > NOW(3);
    ```

## 4. 제공자

| | 모델 목록 (15초) | 답 | 추론 강도 |
| --- | --- | --- | --- |
| OpenAI | `GET api.openai.com/v1/models` | `POST /v1/responses` | `reasoning.effort` 와 `summary: "detailed"` |
| Anthropic | `GET api.anthropic.com/v1/models`, 쪽 끝까지 | `POST /v1/messages` | `output_config.effort` |
| Ollama Cloud | `GET ollama.com/api/tags` | `POST ollama.com/v1/chat/completions` | 없음 |

옛 앱의 라이브러리가 보내던 것과 주소, 머리글, 본문의 글자까지 같다. `tools/compare/golden/trip/ai-answer.json` 과 `ai-models.json` 이 그 기록이다. `reasoning` 은 이름으로 정한 모델에만 보낸다(`takes_effort`).

프롬프트는 사용자 메시지 하나다. 지시문, 여행의 JSON, 그 질문까지의 대화 100개, 질문을 줄로 잇는다. 모델은 대화가 아니라 질문에 적힌 것을 쓴다.

## 5. 제안

- 답의 첫 `{` 부터 마지막 `}` 까지를 읽는다. 변경은 100개까지이고 긴 글자는 자른다.
- `dayIndex` 는 상세에 나온 순서다. 저장된 `day_index` 는 날짜를 지우면 건너뛸 수 있어 쓰지 않는다.
- 여행을 읽은 때의 `revision` 을 함께 저장하고, 적용할 때 다르면 412 `error.aiProposalStale` 다.
- 여행 행을 먼저 잠그고 바뀐 날짜마다 화면의 저장과 같은 함수로 쓴다. 그래서 날짜 수만큼 `revision` 이 오른다. 모두 쓰거나 하나도 쓰지 않는다. 이미 적용한 것을 다시 적용하면 그대로 200 이다.
- 옛 서버가 남긴 `applying` 은 임대가 끝났으면 `approved` 로 읽는다.

## 6. 옛 앱과 다른 점

- 틀린 입력의 `message` 는 라이브러리의 영어 문장 대신 `error.invalidInput` 이다. `code` 는 같다.
- 제공자의 장애로 503 을 줄 때 `Retry-After: 60` 이 붙는다.
- 제안의 제목을 자르는 자리가 이모지의 가운데면 그 이모지를 뺀다. 옛 앱은 반쪽을 남겼다.
- 짝이 없는 서로게이트가 든 제안과 128단계 넘게 겹친 JSON 은 읽을 수 없는 제안이다.
- OpenAI 와 Anthropic 의 답에 모르는 종류의 조각이 있으면 건너뛴다. 옛 앱의 라이브러리는 답 전체를 거절했다.
- 모델 목록은 20쪽까지만 읽는다. 한 쪽이 1,000개다.
- 키에 영문과 숫자가 아닌 라틴 글자(`é` 같은 것)가 있으면 요청을 만들지 못해 503 이다. 옛 앱은 그대로 보냈다. 제공자의 키에는 이런 글자가 없다.
- 쓰지 않던 월 사용량 합계는 옮기지 않았다. 사용량은 hub 의 `ai_usage` 에 날마다 더해 적는다(`src/ai/usage.rs`). 옛 표 `trip_ai_usage` 는 이제 쓰지 않는다.
