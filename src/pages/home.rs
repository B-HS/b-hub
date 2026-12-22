use maud::{DOCTYPE, Html, html};

const STYLE: &str = "
body {
    margin: 0; min-height: 100dvh; min-width: 100dvw; display: flex; justify-content: center; align-items: center;
    flex-direction: column; background: #fafafa; font-family: -apple-system, BlinkMacSystemFont, 'Segoe UI', sans-serif; gap: 1.5rem;
}
img { width: 64px; height: 64px; border-radius: 12px; }
.name { font-size: 1.4rem; font-weight: 700; color: #1a1a1a; margin-top: 0.5rem; }
.description { font-size: 0.95rem; color: #666; text-align: center; line-height: 1.6; max-width: 360px; }
a { color: #999; font-size: 0.85rem; text-decoration: none; }
a:hover { color: #333; text-decoration: underline; }
";

pub async fn show() -> Html {
    html! {
        (DOCTYPE)
        html lang="ko" {
            head {
                meta charset="UTF-8";
                meta name="viewport" content="width=device-width, initial-scale=1.0";
                title { "gumyo.net" }
                link rel="icon" href="/favicon.ico";
                style { (Html::from_already_escaped_const(STYLE)) }
            }
            body {
                img src="/favicon.ico" alt="gumyo.net";
                p.name { "gumyo.net" }
                p.description {
                    "블로그, 날씨, 메일, 음악 등 개인 서비스를 통합 제공하는 API 플랫폼입니다. "
                    "Google 계정을 통해 안전하게 로그인하고 다양한 기능을 이용할 수 있습니다."
                }
                a href="/policy" { "개인정보처리방침 · 서비스 이용약관" }
            }
        }
    }
}
