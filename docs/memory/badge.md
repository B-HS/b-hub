# 배지 그림

주소를 읽어 PNG 나 SVG 배지를 그린다. 코드는 `src/badge`, 그리기는 `src/painter.rs`, 주소는 `src/routes/badge.rs` 에 있다. 규칙의 이유는 `docs/PROCESS.md` 의 "배지 그림" 에 있다.

## 주소

| 주소 | 기본값 |
| --- | --- |
| `GET /api/badge/image` | 빠진 값을 예시로 채운다: 800 × 250, 글자 `Badge` |
| `GET /api/image` | 따로 운영하던 badge 앱의 주소다. `width` 와 `height` 가 없으면 400 이고, 글자가 없으면 아이콘만 그린다 |
| `GET /api/badge/fonts` | 내장 글꼴의 이름과 굵기 |

앞의 두 주소는 기본값만 다르고, 누구나 쓰며, 한도(방문자마다 1분 300회)를 함께 센다. 여러 README 가 이미 쓰므로 주소, 파라미터 이름, 기본값을 바꾸지 않는다. `src/routes/badge.rs` 의 시험이 이것을 지킨다. `/api/image` 는 원본에 없어서 `tools/compare` 와 `endpoint-permissions.md` 에는 나오지 않는다.

## 파라미터

| 이름 | 다른 이름 | 값 |
| --- | --- | --- |
| `width`, `height` | | 1~4096. `250px` 처럼 앞에 숫자가 있으면 읽는다 |
| `text` | | 1000자까지 |
| `font` | | 내장 글꼴(`Inter`, `Noto Sans KR`, `JetBrains Mono`, `Pretendard`)이나 Google Fonts 의 이름. 없으면 `Inter` |
| `fontSize` | | 8~500. 없거나 0 이면 높이의 절반 |
| `fontWeight` | | 100~900 의 100 단위. 기본 400 |
| `color` | `textColor` | `#rgb`, `#rrggbb`, CSS 색 이름. 기본 `#000000` |
| `backgroundColor` | `bgColor` | 위와 같음. 기본 `#ffffff` |
| `icon` | | `public/icon` 에 있는 파일의 이름 |
| `iconUrl` | `cIcon` | 공개된 `https` 주소의 SVG, PNG, JPEG, GIF, WebP, ICO. `http` 는 `https` 로 바꿔 받는다. 적으면 `icon` 을 쓰지 않는다 |
| `iconSize` | | 없거나 0 이하면 글자 크기 × 1.2 |
| `tailwind` | | Tailwind 3 의 클래스. 모르는 것은 무시한다 |
| `css` | | JSON 객체. 허용한 속성(`src/badge/style.rs`)만 적용한다 |
| `format` | | `png`(기본), `svg` |
| `scale` | | `1`(기본), `2`, `3`. PNG 의 픽셀만 늘어난다. SVG 는 무시한다 |

다른 이름을 함께 적으면 값이 비어도 다른 이름이 이긴다. 같은 이름이 두 번 오면 첫 값을 쓰고, 모르는 파라미터는 무시한다. `width × height × scale²` 와 `(iconSize × scale)²` 는 각각 2,000,000 이하다.

## 응답과 캐시

| 응답 | `Cache-Control`, `CDN-Cache-Control` | 서버에 남는 시간 |
| --- | --- | --- |
| 200, 완전한 그림 | `public, max-age=31536000, immutable` | 24시간 |
| 200, 글꼴이나 아이콘이 빠진 그림 | `public, max-age=300` | 5분 |
| 400 `VALIDATION_ERROR` | 저장하지 않는다 | 남지 않는다 |
| 429 `RATE_LIMIT_EXCEEDED` | 저장하지 않는다 | 남지 않는다 |
| 500 `IMAGE_GENERATE_FAILED` | 저장하지 않는다 | 남지 않는다 |

- 주소가 그림 전체를 정한다. 같은 주소의 그림을 바꾸는 배포를 하면, 이미 받은 쪽에는 최대 1년 동안 예전 그림이 남는다.
- 부르는 쪽이 기다리다 끊어도 서버는 그림을 끝까지 만들어 저장한다. 다시 부르면 바로 나온다.
- 서버의 캐시는 메모리에 있고 배포하면 비워진다: 그림 32MB, 아이콘 16MB, 연 글꼴 64MB, 그리기 라이브러리 32MB.
- `X-Cache` 는 이 요청이 그렸으면 `MISS`, 아니면 `HIT` 다. `ETag` 가 같으면 304 다.

## 글꼴 운영

- 내장 글꼴은 `assets/fonts` 에 있고 실행 파일에 들어간다. 글꼴마다 라이선스(OFL 1.1) 파일을 함께 둔다. 추가하려면 파일을 넣고 `src/painter.rs` 의 `LOCAL_FONTS` 에 적는다. 문자별로 나눈 파일(fontsource)보다 전체 글자가 든 파일이 낫다. 나눈 파일은 합쳐도 기호가 빠진다.
- JetBrains Mono 의 `.woff` 네 개(400, 500, 600, 800)는 `fonts.gstatic.com/s/jetbrainsmono/v24` 의 전체 파일이다. 100, 200, 300, 700 은 문자별 파일이고, 거기에 없는 기호는 `every_script!` 의 두 번째 인자로 적은 굵기의 전체 파일로 그린다. 이 네 굵기의 전체 파일을 받으면 `complete!` 로 바꾸고 문자별 파일을 지운다. JetBrains 가 배포하는 2.304 는 글자 모양이 달라 쓰지 않는다.
- 여러 배지가 쓰는 Google 글꼴은 내장하는 편이 낫다. 받아 오는 첫 요청이 수백 ms 걸리고, Google 이 응답하지 않으면 Inter 로 그린다.
- 받은 글꼴은 환경변수 `FONT_DIRECTORY` 의 폴더에 256MB 까지 남고 오래 쓰지 않은 것부터 지운다. 운영에서는 `deploy/compose.yml` 의 볼륨 `home` 안(`/home/nonroot/fonts`)이다. 폴더를 비워도 다시 받으므로 안전하다. 값이 없으면 메모리에만 둔다.
- 글꼴에 없는 글자는 Pretendard 로 그린다. 한자와 이모지는 Pretendard 에도 없어 네모로 나온다. 결합 부호는 늘 Pretendard 로 그린다(`WITHOUT_ACCENTS`). 빼면 `ō` 의 줄표가 옆 글자로 밀린다.

## 무거운 요청

한도의 값은 각 파일의 맨 위에 있다.

| 확인하는 것 | 위치 | 넘으면 |
| --- | --- | --- |
| `css` 값과 `tailwind` 클래스의 길이, 함수의 수, 속성 | `style.rs`, `tailwind.rs` | 그것만 버린다 |
| 외부 그림의 크기, 그리는 데 쓰지 않는 부분 | `icon.rs`, `src/picture.rs` 의 `without_extras` | 큰 그림은 아이콘 없이 그린다. 쓰지 않는 부분은 빼고 연다 |
| 외부 SVG 가 부푸는 크기와 읽는 시간 | `svg.rs` | 아이콘 없이 그린다 |
| 그리는 시간과 메모리의 어림값. 요청한 배율로 센다 | `effort.rs` | 외부 아이콘을 빼고, 그래도 넘으면 400 |
| 동시에 받는 파일 | `icon.rs`, `font.rs` 의 `LOADED_AT_ONCE` | 8초까지 기다리고 빠진 그림으로 다룬다 |
| 동시에 그리는 그림. 큰 그림과 외부 SVG 의 검사는 각각 하나씩 | `painter.rs` 의 `in_turn` | 10초까지 기다리고 500. 아이콘의 검사가 기다리다 끝나면 아이콘 없이 그린다 |

- `effort.rs` 는 그리기 라이브러리의 `unstable` 기능으로 배치 결과를 읽는다. 이 기능은 작은 업데이트에서도 바뀔 수 있어 `Cargo.toml` 에 버전을 고정했다. 올릴 때는 컴파일 오류를 고치고, `effort.rs` 의 시험이 통과하는지 보고, 필터와 그림자의 비용이 달라지지 않았는지 다시 잰다.
- `svg.rs` 는 라이브러리가 읽을 파일을 다시 적는다. 라이브러리를 올릴 때는 파일을 읽는 방법(`svg/mod.rs`, `html/markup.rs`)이 바뀌었는지 본다. 라이브러리가 새 속성이나 참조를 지원하면 `Copies::new` 가 세는 것에 넣는다.
- 다른 서버의 그림은 열기 전에 `without_extras` 를 거친다. SVG 안에 든 그림도 같다. 색 프로필도 빼지만, 그리기 라이브러리가 원래 쓰지 않으므로 색은 그대로다. 라이브러리가 색 프로필을 쓰기 시작하면 여기서 크기를 제한해 남긴다. ICO 는 열 그림 하나만 남긴다.
- `gif` 와 `data-url` 은 라이브러리와 같은 방법으로 파일을 읽으려고 쓴다. `Cargo.lock` 에 라이브러리가 쓰는 것과 다른 버전이 함께 들어가지 않게 한다. 다르면 검사한 것과 그리는 것이 어긋날 수 있다.
- 로그에 `a picture waited too long for its turn` 이 보이면 큰 그림의 요청이 몰린 것이다. 작은 배지와 썸네일은 다른 차례를 쓰므로 영향이 적다.
- 외부 아이콘이 나오지 않으면 파일이 XML 로 맞는지, 2MB 이하인지, 다른 SVG 나 `<text>` 를 많이 담고 있지 않은지, 스타일에 역슬래시나 겹쳐 쓴 규칙이 있는지 본다. 실패는 5분 동안 기억한다.
