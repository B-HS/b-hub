# 서버에 필요한 프로그램

작성: 2026-12-25. 2026-12-26 에 배포가 시험과 운영으로 나뉘었고, 아래는 **시험 서버**의 목록이다. 운영 서버의 것은 비공개로 관리한다. hub 를 실행하는 서버에 무엇이 필요하고 무엇을 설치하지 않는지 적는다. 서버의 사양과 주소는 공개 저장소에 적지 않는다.

서버에 접속해 확인한 것은 아니다. 설치 여부는 이 저장소의 배포 파일과 2026-12-23 의 첫 자동 배포가 성공했다는 기록(`docs/PROCESS.md`)으로 판단했다.

## 목록

| 프로그램 | 쓰는 곳 | 설치 |
| --- | --- | --- |
| Docker 와 Docker Compose | 컨테이너 실행. `deploy/compose.yml` 이 `env_file` 의 `format: raw` 를 쓴다. Compose 2.30 이상이 필요하다 | 있다 |
| bash, OpenSSH 서버, gzip | GitHub Actions 가 SSH 로 접속해 `deploy/activate.sh` 를 실행하고 이미지를 푼다 | 있다 |
| nginx | HTTPS 를 받아 hub 로 넘긴다. 설정은 `deploy/nginx/hub.conf`. Docker 의 내부 DNS 를 쓰므로 hub 와 같은 네트워크의 컨테이너여야 한다 | 있다 |
| MySQL | hub 의 DB. `deploy/prepare-test.sh` 가 이 컨테이너 안의 `mysql` 과 `mysqldump` 를 쓴다 | 있다 |
| TLS 인증서를 갱신하는 프로그램 | nginx 설정이 `/etc/letsencrypt` 의 인증서를 읽는다 | 무엇으로 갱신하는지 확인하지 못했다 |
| KiCad | keyboard-studio 의 기판 그림 변환 | **설치하지 않는다** (사용자 결정 2026-12-25) |

hub 자체는 외부 프로그램을 실행하지 않는다. 이미지에는 실행 파일 `/hub` 하나만 있고 셸도 없다(`Dockerfile`).

## KiCad

### 어디에 쓰나

`gumyo.net` 저장소의 keyboard-studio 가 쓴다. PCB 탭에서 "Render with KiCad" 를 누르면 화면의 서버가 `kicad-cli` 를 실행해 기판 앞면, 뒷면, 회로도의 SVG 와 3D 모델(GLB)을 만든다. hub 와는 관계가 없고, 같은 서버에서 돌게 될 프로그램이라 여기에 적는다.

### 설치하지 않으면

- 그림을 요청하는 주소(`POST /api/kicad/render`)는 503 이고, 화면은 KiCad 가 없다는 안내를 알림으로 보여 준다.
- 배열 편집과 스위치 플레이트, KiCad 파일(`.kicad_pcb`, `.kicad_sch`, `.kicad_pro`) 내려받기는 브라우저에서 만들므로 그대로 된다. 받은 파일은 자기 컴퓨터의 KiCad 로 열 수 있다.

### 부르는 방법

2026-12-25 의 `apps/keyboard-studio/lib/server/kicad.ts` 와 `app/api/kicad/` 를 읽고 적었다.

| 항목 | 지금 코드 |
| --- | --- |
| 찾는 순서 | 환경변수 `KICAD_CLI`, macOS 의 기본 설치 경로, `PATH` 의 `kicad-cli`. 요청마다 다시 찾는다 |
| 요청 | `pcb` 는 필수, `sch` 와 `pro` 와 `includeSwitchModels` 는 선택. 세 파일을 합쳐 8MB 를 넘으면 413 |
| 실행하는 명령 | `pcb export svg` 두 번(앞면, 뒷면), `sch` 가 있으면 `sch export svg`, 마지막에 `pcb export glb`. 차례로 실행한다 |
| 시간 제한 | 명령마다 120초. 요청 전체의 제한은 없어 최악의 경우 480초다 |
| 동시 실행 | 제한이 없다 |
| 결과 파일 | 시스템 임시 폴더의 `keebforge-kicad/<작업 id>/`. 한 시간이 지난 것은 다음 요청 때 지운다. `GET /api/kicad/artifact/<작업 id>/<파일>` 로 내려받는다 |
| 일부 실패 | 요청은 200 이고 실패한 결과의 이름과 이유를 함께 준다 |

로그인 없이 부를 수 있는 주소다.

### 나중에 설치한다면

버전과 용량은 2026-12-25 에 KiCad 와 Debian 의 공식 문서, 공식 Docker 이미지의 목록에서 확인했다. Linux 에서 이 코드를 실행해 본 적은 없다.

**버전.** KiCad 10 을 쓴다. 지금 안정판은 10.0.9 이고 11.0.0 은 출시 후보다.

- 코드가 쓰는 `--mode-single` 은 8.0 의 설명서에 없고 9.0 의 설명서에 있다. 그래서 9 보다 낮으면 안 된다.
- KiCad 는 새 버전의 파일을 옛 버전에서 열 수 없다. 기판에 넣는 풋프린트의 원본이 10 의 형식이라 9 에서 열리는지 확인하지 못했다.

**설치하는 자리.** 화면의 서버가 직접 실행하므로 서버가 아니라 화면의 컨테이너 이미지 안에 있어야 한다.

| 방법 | 내용 | 용량 |
| --- | --- | --- |
| Debian 13 이미지에 패키지 설치 | `trixie-backports` 의 `kicad` 10.0.9. 기본 저장소의 것은 9.0.2 다. `/usr/bin/kicad-cli` 로 설치된다 | `kicad` 패키지만 내려받기 53MB, 설치 221MB. 의존 패키지의 용량은 확인하지 못했다 |
| 위에 3D 모델 추가 | `kicad-packages3d`. `/usr/share/kicad/3dmodels` 에 들어간다 | 내려받기 251MB, 설치 3.3GB |
| 공식 이미지를 바탕으로 사용 | `kicad/kicad:10.0.9`. `kicad-cli` 를 쓰기 위한 이미지다. amd64 만 있다 | 압축한 크기 816MB. 3D 모델이 든 `10.0.9-full` 은 1.45GB. 푼 크기는 확인하지 못했다 |

- 스위치의 3D 모델은 앱이 가지고 있다. 다이오드의 3D 모델만 KiCad 의 모델 폴더에서 찾으므로, 다이오드가 GLB 에서 빠져도 되면 `kicad-packages3d` 는 필요 없을 것으로 본다. 확인하지 못했다.
- 다이오드 모델의 경로는 `KICAD9_3DMODEL_DIR` 로 적혀 있다. KiCad 10 의 설명서는 옛 버전의 경로 변수를 지금 버전의 값으로 바꿔 읽는다고 한다. 앱이 이 폴더를 직접 계산하는 부분은 macOS 의 폴더 구조만 안다.
- 풋프린트와 심볼은 앱이 만드는 파일 안에 들어 있다. 추천 패키지인 `kicad-libraries` 없이 되는지는 확인하지 못했다.

**환경변수.** 지금 앱은 `KICAD_CLI` 이고, 앱들을 하나로 합치면 `KEYBOARD_KICAD_CLI` 로 바뀐다. 실행 파일의 전체 경로를 넣는다. Debian 패키지는 `PATH` 에 설치되므로 비워도 찾는다.

**디스크와 메모리.** KiCad 의 공식 요구 사양은 메모리 최소 1GB, 권장 2GB 초과, 빈 디스크 최대 10GB 다. 화면까지 띄우는 프로그램 전체의 기준이고 `kicad-cli` 만의 값은 문서에 없다. 변환 한 번에 드는 메모리와 시간은 재지 않았다. 설치하기 전에 가장 큰 배열로 재고 컨테이너의 메모리 상한을 정한다.

**제한.** 로그인 없는 주소가 무거운 프로그램을 실행하므로 아래를 모두 갖춘 뒤에 켠다.

| 항목 | 값 | 지금 상태 |
| --- | --- | --- |
| 동시 실행 | 1 | 코드에 없다. 만들어야 한다 |
| 시간 | 요청 하나에 최대 120초 | 명령마다 120초다. 요청 전체의 제한으로 바꿔야 한다 |
| nginx 의 요청 수 | `/api/kicad/render` 에 `limit_req` 와 `limit_conn` | 없다. 횟수는 정하지 않았다 |
| nginx 의 본문 크기 | 20MB. JSON 으로 감싸면 8MB 의 파일이 더 커진다 | 없다 |
| nginx 의 대기 시간 | `proxy_read_timeout` 을 120초보다 길게 | 없다. nginx 의 기본값은 60초다 |
| Next.js 의 본문 크기 | proxy 를 거치면 10MB 에서 잘리므로 `proxyClientMaxBodySize` 를 20MB 로 | 설정하지 않기로 했다. 설치하면 바꾼다 |

- nginx 는 방문자가 연결을 끊으면 요청을 끝난 것으로 본다. 프로그램은 계속 돌 수 있으므로 동시 실행은 앱에서도 막는다.
- 결과 파일은 만든 컨테이너의 임시 폴더에 있다. 컨테이너를 여러 개 띄우면 다른 컨테이너가 찾지 못한다.

### 확인한 문서

- [시스템 요구 사양](https://www.kicad.org/help/system-requirements/), [Linux 설치](https://www.kicad.org/download/linux-distros/), [Docker 이미지](https://www.kicad.org/download/docker/), [10.0.9 출시](https://www.kicad.org/blog/2026/12/KiCad-10.0.9-Release/)
- 명령의 옵션: [8.0](https://docs.kicad.org/8.0/en/cli/cli.html), [9.0](https://docs.kicad.org/9.0/en/cli/cli.html), [10.0](https://docs.kicad.org/10.0/en/cli/cli.html). 파일 호환과 경로 변수: [KiCad 10.0 설명서](https://docs.kicad.org/10.0/en/kicad/kicad.html)
- 용량: [Debian 의 kicad](https://packages.debian.org/trixie-backports/kicad), [kicad-packages3d](https://packages.debian.org/trixie-backports/kicad-packages3d), [Docker Hub 의 태그](https://hub.docker.com/r/kicad/kicad/tags)
