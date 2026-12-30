# 정기 작업

작성: 2026-12-26. 시각은 서버의 cron 이 알리고, 실행과 기록은 hub 가 한다. 작업의 목록, 처음 켜는 방법, 앱의 작업을 더하는 규칙을 적는다. 코드는 `src/jobs.rs` 와 `src/routes/jobs.rs` 에 있다.

hub 가 스스로 돌지 않는 이유: 같은 이미지가 시험 서버와 운영에서 돈다. cron 을 넣지 않은 서버에서는 아무것도 돌지 않는다.

## 1. 작업

시각은 UTC 다. 20:00~20:30 에는 작업을 두지 않는다. `deploy/crontab` 이 이 시간을 피하고 모든 작업을 담는지 `cargo test` 가 확인한다.

| 시각 | 작업 | 하는 일 | 한 번에 하는 양 |
| --- | --- | --- | --- |
| 03:00 | `drive/evict-r2` | 30일 동안 열지 않았고 Google Drive 에도 있는 비공개 파일을 R2 에서 지운다 | 약 500개 |
| 04:20 | `api/archive-metrics` | 7일이 지난 측정 기록을 R2 로 옮긴다 | 3일치 |
| 04:40 | `api/purge-logs` | 보관 기한이 지난 로그, 요청 기록, 메일 동기화의 기록을 지운다 | 200초 |
| 05:00 | `drive/auto-promote` | 최근 30일 안에 열었고 모두 5번 이상 연 파일을 R2 로 복사한다 | 50개 |
| 05:20 | `drive/clean-uploads` | 하루가 지나도 끝나지 않은 업로드를 지운다 | 500개 |
| 켜지 않음 | `trip/run-ai-jobs` | hub 가 스스로 한다(`trip-ai.md` 3절). 서버의 crontab 에서 줄을 지울 때까지 404 가 쌓이지 않게 남겨 두었고, 그 뒤에 지운다 | 20개 |
| 05:10 | `trip/purge-keys` | trip 개발자 API 의 지난 중복 확인 기록을 지운다 | 종류마다 10,000행 |
| 05:15 | `trip/purge-pictures` | 하루가 지났고 어디에도 쓰지 않는 trip 의 그림을 지운다. 설정이 지우기를 막으면 목록만 준다 | 100개 |
| 05:25 | `iidx/purge-pictures` | 7일이 지났고 프로필과 글이 보여 주지 않는 그림을 저장소와 함께 지운다. 켜기 전에 미리 보기의 목록을 본다 | 100개 |
| 05:30 | `auth/purge-expired` | 끝난 지 하루가 지난 세션과 로그인 시도를 지운다 | 표마다 50,000행 |
| 토요일 13:10~16:40, 30분마다 | `luck/fill-draws` | 빠진 추첨 결과를 받는다 | 최근 20회 |
| 15:00 | `rbms/refresh-tables` | 다른 사이트의 난이도표 둘을 받아 두고 그 코스와 단위를 맞춘다. 표 하나가 실패해도 성공이다(`rbms.md` 15절) | 표 2개 |
| 18:00 | `iidx/sync-catalog` | 곡 목록을 다시 받는다. 오늘 받았으면 그대로 둔다 | 목록 1개 |
| 05:40 | `api/review-jobs` | 제때 성공하지 못한 작업을 알리고, 90일이 지난 실행 기록을 지운다 | 10,000행 |
| 켜지 않음 | `blog/purge-messages` | 지운 지 30일이 지난 메시지와 그림을 완전히 지운다 | **제한 없음** |

**`drive/evict-r2` 는 다른 사본이 있는 파일만 지운다.** Google Drive 에 연결되지 않은 서버에서는 `SERVICE_NOT_CONFIGURED` 로 실패한다. 파일마다 지우기 전에 Drive 에 같은 크기로 있고 휴지통에 없는지 물어본다. 없으면 R2 에 남기고 `missingOnGoogleDrive` 로 센다. 이 수가 0 이 아니면 서버 로그에 파일의 번호가 있다. R2 의 사본이 마지막일 수 있으므로 Drive 에 다시 올리거나 원인을 찾는다. Google 이 답하지 않은 파일은 남기고 다음에 다시 본다.

`api/purge-logs` 가 시간 안에 다 지우지 못하면 결과에 `isUnfinished: true` 가 있고 다음 실행이 이어서 지운다. 날마다 이러면 쌓이는 것이 지우는 것보다 많다는 뜻이다.

`blog/purge-messages` 는 정기로 돌리지 않는다(사용자 결정, 2026-12-27). 전에도 주소만 있고 부르는 cron 이 없었다.

## 2. 주소

| 주소 | 하는 일 |
| --- | --- |
| `POST /api/jobs/<부분>/<작업>` | 작업을 실행하고 끝나면 결과를 준다 |
| `POST /api/jobs/<부분>/<작업>?dryRun=true` | 아무것도 바꾸지 않고, 실행을 되풀이하면 모두 몇 건을 처리하게 될지 알려 준다. 실행 기록도 남기지 않는다 |
| `GET /api/jobs` | 작업마다의 마지막 실행과 마지막 성공. 로그 조회 권한(admin, operator)이 있는 사람이 본다 |

- 실행은 `Authorization: Bearer <CRON_SECRET>` 이 있어야 한다. 비어 있으면 모두 거절한다.
- `dryRun` 의 답은 실제로 실행한 답과 모양이 같다. 다만 한 번에 하는 양의 제한 없이 센다. `drive/evict-r2` 는 이때도 모든 파일을 Google Drive 에 물어보므로 파일이 많으면 몇 분이 걸리고, Google 이 답하지 않는 파일이 있으면 수를 내지 않고 실패한다. `blog/purge-messages` 의 그림은 다른 글에서 쓰는 것까지 세므로 실제보다 많을 수 있다.
- 모르는 옵션은 400 이다. `dryrun=true` 처럼 잘못 적은 요청이 실제로 지우지 않게 한다.
- 작업마다 따로 있던 옛 주소(`/api/drive/lifecycle/*`, `/api/blog/lifecycle/purge-messages`, `/api/metrics/archive`, `GET /api/logs/purge`)는 2026-12-28 에 지웠다. hub 앞의 nginx 는 `/api/jobs/<부분>/<작업>` 을 밖에 열지 않는다. 관리자가 쓰는 `GET /api/jobs` 와 `POST /api/logs/purge` 는 연다.
- 관리자가 화면에서 부르는 `POST /api/logs/purge` 는 정기 작업이 아니다. 전과 같이 로그만 지운다.

### 실행하지 않는 경우

답은 200 이고 `result` 대신 이유가 있다.

| `skipped` | 이유 |
| --- | --- |
| `already_running` | 같은 작업이 돌고 있다. 다른 컨테이너에서 돌아도 마찬가지다 |
| `switched_off` | 그 앱의 스위치가 `on` 이 아니다(`apps.md` 4절). `dryRun` 은 꺼진 앱에서도 된다 |

## 3. 처음 켜기

밀린 것이 한꺼번에 지워지지 않게, 작업마다 먼저 수를 확인한다.

1. `CRON_SECRET` 을 정해 hub 의 환경변수에 넣는다. `openssl rand -hex 32` 로 만든다. `UPLOAD_SERVER_SECRET` 과 다르게 한다.
2. 서버의 hub 폴더에 `deploy/run-job.sh` 를 두고 `cron.conf` 를 만든다. 비밀 값이 명령줄에 나오면 프로세스 목록에 보이므로 파일로 준다. `chmod 600 cron.conf` 로 소유자만 읽게 한다. 두 파일은 배포할 때 저절로 옮겨지지 않는다.

    ```
    header = "Authorization: Bearer <CRON_SECRET 의 값>"
    ```

3. 작업마다 수를 본다. 표의 "한 번에 하는 양" 과 견줘 며칠이 걸릴지도 확인한다.

    ```bash
    HUB_ORIGIN=<hub 의 주소> bash run-job.sh drive/clean-uploads --dry-run
    ```

4. 수가 뜻밖이면 멈추고 자료를 본다. 맞으면 `--dry-run` 없이 한 번 실행하고 결과를 확인한다.
5. `timedatectl` 로 서버의 시각이 UTC 인지 본다. `deploy/crontab` 의 `HUB_ORIGIN` 과 `HUB_FOLDER` 를 채워 `crontab -e` 로 넣는다. 확인을 마치지 않은 작업의 줄은 뺀다.
6. 옛 cron 을 끈다. 겹쳐도 한 번에 하나만 돌지만 같은 일을 두 번 하게 된다.

시험 서버에는 crontab 을 넣지 않는다. `deploy/compose.yml` 은 `CRON_SECRET` 을 비운다.

## 4. 기록과 알림

실행마다 `job_run` 에 한 줄이 남는다. 실행하지 않은 것과 `dryRun` 은 남지 않고, 90일 뒤에 지운다.

| `status` | 뜻 |
| --- | --- |
| `running` | 도는 중. 서버가 끝나며 끊긴 것도 다음 실행까지 이렇게 보인다 |
| `succeeded` | `result` 에 처리한 수가 있다 |
| `failed` | `error_code` 에 이유가 있다. `log_events` 에 `JOB_FAILED` 로도 남아 Discord 로 간다 |
| `interrupted` | 끝나기 전에 서버가 멈췄다. 같은 작업이 다음에 시작할 때 이렇게 바뀐다 |

- 기한 안에 성공하지 못한 작업은 `api/review-jobs` 가 `JOB_OVERDUE` 하나로 모아 알린다. 하루에 한 번 도는 작업의 기한은 25시간이다. 새로 넣은 작업은 다른 작업의 기록이 기한보다 오래됐으면 첫 실행 전에 한 번 알릴 수 있다.
- **cron 이 통째로 멈추면 이 알림도 오지 않는다.** `GET /api/jobs` 의 `lastSucceededAt` 을 본다.
- `run-job.sh` 는 290초까지 기다린다. 그 전에 끊겨도 hub 는 끝까지 하고 결과를 `job_run` 에 적는다. 서버를 끝낼 때는 45초까지만 기다린다.
- 실행 요청은 `api_request_log` 에 남기지 않는다.

## 5. 앱의 작업 더하기

`src/routes/<앱>/mod.rs` 의 `JOBS` 에 넣고 `deploy/crontab` 에 줄을 더한다. 다른 파일은 고치지 않는다.

```rust
pub const JOBS: [Job; 1] = [Job {
    domain: Domain::Iidx,
    name: "sync-catalog",
    overdue_after: DAILY,
    run: |state| async move { to_result(state.apps.iidx.sync_catalog().await?) }.boxed(),
    preview: |state| async move { to_result(state.apps.iidx.compare_catalog().await?) }.boxed(),
}];
```

- `Job`, `DAILY`, `to_result` 는 `crate::jobs` 에 있다.
- `preview` 는 `run` 과 같은 모양으로 답하고 아무것도 바꾸지 않는다. 무엇을 지울지 고르는 조건은 한 번만 적어 둘이 함께 쓴다.
- `run` 은 중간에 끊겨도 다음에 이어 할 수 있게 만든다. 밀린 것이 많을 때를 위해 한 번에 하는 양을 정한다.
- 오래 걸리는 조회는 `state.app_databases.jobs` 를 쓴다. 접속이 3개, 조회 제한이 120초다. 접속 하나를 잡은 채 다른 접속을 기다리지 않는다. 도는 작업마다 순서를 지키는 접속 하나를 풀 밖에서 따로 쓴다.
- 먼저 정기 작업이 꼭 필요한지 본다. crontab 은 배포로 바뀌지 않아 사용자가 서버에서 손으로 넣어야 한다. 메모는 정기 작업을 쓰지 않고, 정리를 사용자가 하는 일에 붙인다(`memo/design.md` 13절).
- 요청이 생기자마자 해야 하는 일은 cron 을 기다리지 않고 `Background` 로 바로 시작한다.
- 매분 도는 작업은 만들지 않는다. 실행할 때를 DB 에서 아는 일은 hub 가 그때까지 자다가 스스로 한다(메모의 알림, trip 의 AI 일).

## 6. 작업 빼기

코드에서는 `JOBS` 의 항목과 `deploy/crontab` 의 줄을 함께 지운다. 배포는 서버의 crontab 을 고치지 않으므로 서버에서 따로 지운다. **서버의 crontab 을 먼저 고치고 바로 배포한다.**

| 사이의 상태 | 일어나는 일 |
| --- | --- |
| crontab 만 고침 | 새로 부르지 않을 뿐이다. 기한을 넘긴 채 05:40 의 `api/review-jobs` 를 만나면 `JOB_OVERDUE` 를 알리므로 그 전에 배포한다 |
| 배포만 함 | 옛 crontab 이 없어진 작업을 부른다. hub 는 404 로 답하고 아무 일도 하지 않지만, `log_events` 에 `NOT_FOUND` 경고가 남고 `run-job.sh` 의 기록이 실패로 끝난다. 그 기록을 보는 서버의 감시가 하루쯤 실패로 알린다 |

서버에 둔 crontab 파일의 자리와 계정은 비공개 저장소에 있다. 아래는 `trender/collect` 를 뺄 때다.

```bash
file=<서버에 둔 crontab 파일>
account=<정기 작업을 돌리는 계정>
sudo crontab -u "$account" -l | diff - "$file"
sudo cp "$file" /root/crontab.before-trender
sudo sed -i '/run-job\.sh" trender\/collect /d' "$file"
sudo diff /root/crontab.before-trender "$file"
sudo crontab -u "$account" "$file"
```

- 첫 `diff` 는 아무것도 내지 않아야 한다. 다르면 파일이 지금 도는 것과 다르므로 멈추고 견준다. 둘째 `diff` 에는 지운 줄만 나와야 한다.
- 되돌리기는 사본을 `$file` 로 복사하고 마지막 명령을 다시 실행하는 것이다.
- 뺀 작업은 `GET /api/jobs` 와 늦은 작업의 알림에 나오지 않는다. `job_run` 의 기록은 90일 뒤에 지워진다.
