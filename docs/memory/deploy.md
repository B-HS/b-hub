# 배포

작성: 2026-12-26. GitHub Actions 가 검사하고, 이미지를 만들고, 서버로 보내는 방법과 등록할 값을 적는다. 서버의 주소, 폴더, 계정, 구성은 공개 저장소에 적지 않는다. 운영 서버의 스크립트와 compose 는 비공개로 관리한다.

## 1. 워크플로

| 파일 | 시작 | 하는 일 |
| --- | --- | --- |
| `.github/workflows/check.yml` | `prod` 가 아닌 모든 브랜치의 push, PR | 형식 검사, clippy, 시험. secret 을 쓰지 않는다 |
| `.github/workflows/deploy.yml` | `prod` 브랜치에 push, 또는 직접 시작 | 같은 커밋을 검사하고, 통과하면 운영에 배포한다 |
| `.github/workflows/hub.yml` | 직접 시작 | 같은 커밋을 검사하고, 통과하면 시험 서버에 배포한다 |

- 문서만 바꾼 push 와 PR 은 검사를 건너뛴다. `prod` 에 push 하면 문서만 바뀌어도 배포한다. 경로로 거르면 새로 만든 브랜치의 첫 push 가 배포되지 않는다.
- 배포는 검사를 통과한 커밋만 보낸다. 같은 커밋이 다른 브랜치에서 이미 통과했거나 검사 중이면 그 결과를 쓰고, 없으면 직접 검사한다. 이미지는 검사를 기다리는 동안 만든다. 그래서 `git push origin <브랜치> <브랜치>:prod` 로 함께 올리는 것이 가장 빠르다. 시험 서버의 배포는 늘 직접 검사한다.
- 브랜치의 검사는 그 브랜치에서 마지막으로 통과한 커밋과 견줘, 앱 하나의 파일만 바뀌었으면 다른 앱의 시험을 건너뛴다(`.github/unaffected-tests.sh`). 앱끼리 코드를 쓰지 않는다는 규칙을 시험이 지키기 때문에 할 수 있다. 공통 코드, 마이그레이션, 설정이 바뀌면 모두 돌린다.
- 검사에 쓸 Rust 를 설치하고 MySQL 을 띄우는 일은 `.github/actions/prepare`, 릴리스를 빌드해 이미지로 묶는 일은 `.github/actions/image` 에 있다. Rust 의 버전은 두 곳에 있고 함께 바꾼다.
- 이미지의 바탕(`Dockerfile`), MySQL, 빌드하는 Rust, cosign 은 다이제스트로 고정한다. 올릴 때 이름표와 다이제스트를 함께 바꾼다. 새 값은 `docker buildx imagetools inspect <이미지>` 의 첫 `Digest` 다.
- 이미지를 artifact 로 올리지 않는다. 공개 저장소의 artifact 는 로그인한 누구나 받는다. 그래서 만들기와 보내기가 job 하나에 있다. 비밀 값은 보내는 단계의 `env` 에만 넣는다.
- 빌드하면 크레이트마다의 `build.rs` 와 매크로가 실행된다. 그래서 `cargo build` 는 권한을 뺀 컨테이너에서 한다. 소스는 읽기만 하고 `target` 에만 쓴다. 서명에 쓰는 토큰은 넘기지 않고, 빌드가 띄운 프로그램은 컨테이너와 함께 끝난다. 배포하는 job 에서 `cargo` 를 바로 부르지 않는다. 의존성은 이 빌드만 쓰는 이름의 캐시에서 가져온다. 캐시는 같은 브랜치와 기본 브랜치의 것만 읽힌다. hub 자체는 매번 컴파일한다.
- 기록도 공개다. 서버의 주소나 오류의 내용이 나오는 명령의 출력은 버린다.

### 직접 시작하기

두 파일이 기본 브랜치에 없어서 Actions 화면에 시작 버튼이 없다. 한 번이라도 돈 워크플로는 명령으로 시작할 수 있다([GitHub 문서](https://docs.github.com/en/actions/reference/workflows-and-actions/events-that-trigger-workflows)). `hub.yml` 은 전에 돌았다. `deploy.yml` 은 첫 실행을 push 로 한다.

```bash
gh workflow run hub.yml --ref rust-migration
gh workflow run deploy.yml --ref prod
```

## 2. 운영 배포

1. 배포할 커밋을 `prod` 에 push 한다.

    ```bash
    git push origin feat/apps:prod
    ```

2. 검사가 통과하면 이미지를 만든다. 이름표는 `hub:<커밋 40자>` 이고 라벨 `org.opencontainers.image.revision` 에도 커밋이 있다. `latest` 는 쓰지 않는다.
3. cosign 으로 서명한다. 키는 없다. GitHub 가 이 저장소, 이 브랜치, 이 워크플로에만 주는 신분으로 서명한다. **서버는 이 서명이 맞는 이미지만 받는다. 워크플로 파일의 이름이나 브랜치를 바꾸면 서버의 설정도 바꾼다.** cosign 의 버전은 서버가 확인할 때 쓰는 것과 같게 고정했다.
4. WireGuard 로 들어가 `deploy <커밋>` 하나를 부른다. 표준 입력의 첫 줄은 서명(base64), 나머지는 `docker save | gzip` 의 결과다.
5. 서버가 마이그레이션을 돌리고, 새 hub 가 준비된 것을 확인한 뒤 옛 것과 바꾼다. 어느 단계든 실패하면 옛 hub 가 계속 돌고 워크플로가 실패로 끝난다. 이유는 서버의 기록에만 있다. 받기만 하고 켜지 않도록 해 둔 동안에는 마지막 줄이 `held` 다.

**워크플로가 연결 오류로 끝났으면 서버의 지금 커밋부터 확인한다.** 이미지를 다 보낸 뒤에 연결만 끊기면 서버는 배포를 끝까지 하므로 새 hub 가 돌고 있을 수 있다.

마이그레이션이 도중에 끊기면(서버나 DB 가 꺼진 경우) `hub_migration` 에 `success = 0` 인 행이 남고, 그 뒤의 배포는 모두 실패한다. 할 일은 `/hub migrate` 가 `중간에 멈췄습니다` 라는 오류에 함께 적는다. DB 서버가 다시 시작하는 시간(20:00~20:30 UTC)을 앞두고 배포하지 않는다. 자료를 옮기는 날에는 옮기기가 끝날 때까지 `prod` 에 push 하지 않는다.

되돌리기는 서버에서 관리자가 한다. 배포 키로는 할 수 없다. 이미지만 되돌리고 DB 의 구조는 되돌리지 않으므로, 마이그레이션은 직전 이미지에서도 돌아가야 한다(`docs/memory/database.md`).

두 저장소가 WireGuard 피어 하나를 함께 쓴다. 같은 순간에 배포하면 한쪽이 끊길 수 있다. 실패한 쪽을 다시 돌린다.

### 이미지가 지키는 것

운영과 시험의 compose 가 이것에 기댄다. 바꾸면 두 쪽을 함께 바꾼다.

| 항목 | 값 |
| --- | --- |
| 포트 | `PORT`. 비우면 9999 |
| 준비 확인 | `GET /api/health/ready`. DB 를 읽고 빠진 마이그레이션이 없으면 200 |
| 마이그레이션 | `migrate`. `DATABASE_URL` 만 있으면 되고, 실패하면 0 이 아닌 값으로 끝난다 |
| 쓰는 폴더 | `/home/nonroot` 의 볼륨 하나. 나머지 파일 시스템은 읽기 전용이어도 되고 `/tmp` 는 tmpfs 면 된다 |
| 권한 | root 가 아닌 사용자로 돈다. 리눅스 capability 가 필요 없다 |
| 끝내기 | 멈추라는 신호 뒤 최대 50초. `stop_grace_period` 는 60초 |
| 메모리 | 이미지의 `MALLOC_*` 를 지우거나 덮어쓰지 않는다. glibc 는 기본값으로 두면 끝난 일의 메모리를 돌려주지 않는다. 연결마다 커널이 잡는 버퍼도 컨테이너의 메모리로 세므로 `src/listener.rs` 가 작게 정한다. 잰 결과는 5절에 있다 |

## 3. GitHub 에 등록할 것

`prod` environment 를 만들고 아래 값을 넣는다. 브랜치 보호와 배포 승인은 쓰지 않기로 했다(사용자 결정 2026-12-26). `prod` 에 들어간 커밋은 바로 운영에 배포된다.

| environment secret | 내용 |
| --- | --- |
| `WIREGUARD_CONFIG` | 배포용 피어의 설정 파일 전체 |
| `DEPLOY_SSH_KEY` | 배포 개인 키 |
| `DEPLOY_HOST` | 접속할 주소 |
| `DEPLOY_KNOWN_HOSTS` | 그 주소의 호스트 키. `known_hosts` 의 한 줄 그대로 |

운영의 환경변수는 GitHub 에 두지 않는다. 서버의 파일에만 있고 이름은 `.env.example` 에 있다. 서버를 실행하는 DB 계정에는 표를 만들거나 지우는 권한을 주지 않고, `migrate` 만 다른 계정으로 돌린다.

시험 서버는 `test` environment 를 쓴다. 배포할 수 있는 브랜치를 `rust-migration` 하나로 제한하고 secret 을 넣는다: `HOST_IP`, `HOST_PORT`, `HOST_CREDENTIAL`(SSH 개인 키), `HOST_KNOWN_HOSTS`, `TARGET_ROOT_FOLDER`(서버의 hub 폴더). 사용자 이름은 변수 `HOST_USER` 이고 기본값은 `hs` 다. 저장소의 secret 은 어느 브랜치의 워크플로든 읽으므로 두지 않는다. 같은 이름이 저장소에 있으면 environment 로 옮긴 뒤 지운다.

## 4. 시험 서버

`deploy/activate.sh`, `compose.yml`, `prepare-test.sh`, `nginx/hub.conf` 는 시험 서버 전용이다. 운영에 쓰지 않고, `hub_test` 만 쓰게 하는 확인을 풀지 않는다.

1. `hub.yml` 이 이미지와 두 파일을 보내고 `activate.sh` 를 부른다. 환경변수는 옮기지 않는다. 서버의 hub 폴더에 있는 `.env` 를 사람이 고친다.
2. `activate.sh` 가 새 이미지로 `/hub migrate` 를 돌린 뒤 컨테이너를 바꾼다. 마이그레이션이 실패하면 옛 컨테이너가 계속 돈다.
3. DB 를 읽는 주소가 응답하지 않으면 직전 이미지로 되돌리고 실패로 끝난다.

### 시험 서버의 환경변수

`.env` 에는 시험용으로 따로 만든 값만 넣는다. 값을 잘못 넣어도 운영에 닿지 않도록, 운영의 파일을 지우거나, 운영에서 통하는 것에 서명하거나, 사용자의 AI 요금을 쓰게 하는 값은 `deploy/compose.yml` 의 `environment` 가 비운다. **환경변수를 더하면 여기서 비우거나 `src/config.rs` 의 시험에 있는 `SHARED` 목록에 더한다.** `.env.example` 의 이름이 둘 가운데 어디에도 없으면 `cargo test` 가 실패한다. 아직 합치지 않은 앱의 `IIDX_R2_*`, `TRIP_R2_*`, `TRIP_APP_ENCRYPTION_KEY`, `LAZY_JWT_SECRET` 은 미리 비워 두었다.

### 시험용 DB

`deploy/prepare-test.sh` 가 운영 DB 를 `hub_test` 로 복사하고, 복사본에서 세션, 외부 계정의 자격증명, 앱의 토큰과 AI 키와 비밀번호를 지운다. 그다음 `hub_test` 만 쓸 수 있는 같은 이름의 계정을 만들어 주소를 `database.env` 에 적는다. MySQL 의 root 비밀번호를 물으므로 사용자가 실행한다.

- `database.env` 의 계정과 DB 가 모두 `hub_test` 가 아니면 `activate.sh` 가 멈춘다. 전에 만든 `hub_test` 는 지우고 스크립트를 다시 실행한다.
- 복사한 뒤 한 번은 `bash activate.sh migrate --baseline 20261226000000` 을 실행한다. 이유는 `docs/PROCESS.md` 의 "배포 전에 운영 DB 에 넣을 스키마 변경" 에 있다.
- 크론은 넣지 않는다. `CRON_SECRET` 과 `UPLOAD_SERVER_SECRET` 이 모두 비어 있어 작업의 요청은 거절된다.

## 5. 확인

2026-12-26, 로컬 도커(Linux arm64)와 릴리스 이미지로 확인했다. **GitHub Actions 와 서버에서는 아직 한 번도 돌리지 않았다.**

| 확인한 것 | 결과 |
| --- | --- |
| 운영의 조건(읽기 전용, capability 없음, 512MB, 줄인 DB 계정)에서 컨테이너 둘을 번갈아 띄우기 | 새 것이 준비될 때까지 옛 것이 답한다. 로그인 정리, 업로드 정리, 로그 정리, 늦은 작업 확인, 배지 그림이 이 조건에서 된다 |
| 마이그레이션 실패, 시작 실패 | 옛 것이 계속 답한다 |
| 되돌리기 | 더 새로운 마이그레이션이 기록된 DB 에서도 앞 이미지가 준비된다 |
| 실행 계정으로 `migrate` | DB 가 거절한다 |
| `activate.sh`(가짜 docker 와 실제 도커) | 기준을 적지 않은 복사본, 성공, 마이그레이션 실패, 시작 실패, 되돌리기 |
| `prepare-test.sh` | 앱의 표가 있는 DB 와 없는 DB 를 복사했다. 비밀이 남지 않고, 만든 계정은 원본 DB 를 읽지 못한다 |
| 두 워크플로의 보내는 단계 | 운영은 실제 sshd 에 150MB 를 보내 같은 파일을 받았고, 거절과 WireGuard 실패, 틀린 호스트 키가 실패로 끝난다. 시험은 가짜 ssh 로만 봤다 |
| `.github/actions/image`(Linux arm64) | 액션에 적은 명령 그대로(메모리 7GB 제한과 `-j 1` 만 더해) 캐시 없이 13분에 끝났다. 만든 이미지로 빈 DB 에 `migrate` 가 된다. 같은 컨테이너에서 소스에 쓰지 못하고, 서명용 토큰의 환경변수가 없고, 띄운 프로그램이 남지 않는다 |
| cosign 이미지 | 키로 서명한 것만 봤다 |
| `cargo test` 734개 | `innodb-native-foreign-keys = ON` 과 UTC 에서 모두 통과 |
| 다섯 앱을 켠 부하(2026-12-27, 512MB, CPU 2개, 다른 컨테이너의 MySQL) | 지어낸 자료로 쟀다. 게임은 사람 200명, 판 62만, 추적 2만이고 여행은 2,240개다. 초당 40개를 32분 동안 보내며 로그인, 프로필, 훈련곡, 난이도표, 가져오기, 그림 올리기 등 13가지를 1분마다 한꺼번에 겹쳤다. 약 82,000개 가운데 5xx 는 없다. 가벼운 요청은 절반이 2.5ms, 95% 가 30ms 안이다. 메모리는 처음 40MB, 보통 때 80~130MB, 가장 많을 때 292MB 이고 10분 뒤부터 바닥이 늘지 않았다 |
| 25MB 파일 여럿과 위의 일이 함께 몰릴 때 | 5분 동안 가장 많을 때 451MB 다. 본문과 파일의 자리(`apps.md` 5절)와 작은 연결 버퍼가 모두 있어야 512MB 안에 든다. 이미지의 `MALLOC_*` 를 빼면 큰 파일이 없는 4분의 부하에서도 324MB 이던 것이 485MB 가 됐다 |
| 오래 걸리는 것 | R-BMS 의 순위표는 60초마다 처음 여는 사람이 모두를 다시 세는 동안 기다린다. 판 62만, 최고 기록 38만에서 4~9초이고, 세는 동안 DB 의 CPU 를 하나쯤 쓴다. 색인으로는 3분의 1만 줄어든다 |

남은 것

- GitHub 의 신분으로 한 서명, WireGuard 연결, amd64 이미지는 첫 배포에서 본다.
- hub 를 컴파일할 때 메모리가 많이 든다. 로컬에서 6GB 로 막은 컨테이너가 여러 작업을 함께 돌리다 넘쳤고, `-j 1` 로 끝났다. Actions 가 메모리 부족으로 끊기면 `.github/actions/image` 의 `cargo build` 에 `-j` 를 준다.
