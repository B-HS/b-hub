use maud::{DOCTYPE, Html, html};

struct Document {
    title: &'static str,
    updated: &'static str,
    /// Headings with the lines below them.
    sections: &'static [(&'static str, &'static [&'static str])],
}

const PRIVACY: Document = Document {
    title: "개인정보처리방침",
    updated: "2026-03-10",
    sections: &[
        (
            "1. 개인정보의 수집 및 이용 목적",
            &[
                "본 서비스는 다음의 목적을 위해 개인정보를 수집 및 이용합니다.",
                "- 서비스 제공 및 운영",
                "- Google OAuth를 통한 사용자 인증",
                "- 서비스 개선 및 맞춤형 기능 제공",
            ],
        ),
        (
            "2. 수집하는 개인정보 항목",
            &[
                "Google OAuth를 통해 다음 정보를 수집합니다.",
                "- 이메일 주소",
                "- 프로필 이름",
                "- 프로필 이미지 URL",
            ],
        ),
        (
            "3. 개인정보의 보유 및 이용 기간",
            &["수집된 개인정보는 서비스 이용 기간 동안 보유하며, 회원 탈퇴 시 즉시 파기합니다."],
        ),
        (
            "4. 개인정보의 제3자 제공",
            &["본 서비스는 사용자의 동의 없이 개인정보를 제3자에게 제공하지 않습니다."],
        ),
        (
            "5. 개인정보의 파기",
            &["개인정보의 수집 및 이용 목적이 달성된 후에는 해당 정보를 지체 없이 파기합니다."],
        ),
        (
            "6. 이용자의 권리",
            &["이용자는 언제든지 자신의 개인정보에 대해 열람, 수정, 삭제를 요청할 수 있습니다."],
        ),
        ("7. 문의처", &["개인정보 관련 문의: hs@gumyo.net"]),
    ],
};

const TERMS: Document = Document {
    title: "서비스 이용약관",
    updated: "2026-03-10",
    sections: &[
        (
            "1. 목적",
            &["본 약관은 gumyo.net(이하 \"서비스\")이 제공하는 서비스의 이용 조건 및 절차에 관한 사항을 규정합니다."],
        ),
        (
            "2. 서비스의 제공",
            &["서비스는 Google OAuth를 통한 인증 기반의 기능을 제공하며, 서비스의 내용은 운영자의 판단에 따라 변경될 수 있습니다."],
        ),
        (
            "3. 이용자의 의무",
            &[
                "이용자는 다음 행위를 해서는 안 됩니다.",
                "- 타인의 정보를 도용하는 행위",
                "- 서비스의 정상적인 운영을 방해하는 행위",
                "- 관련 법령에 위반되는 행위",
            ],
        ),
        (
            "4. 서비스의 중단",
            &["운영자는 시스템 점검, 장비 교체, 기타 불가피한 사유로 서비스를 일시적으로 중단할 수 있습니다."],
        ),
        (
            "5. 면책 조항",
            &["운영자는 천재지변, 기타 불가항력적 사유로 인한 서비스 중단에 대해 책임을 지지 않습니다."],
        ),
        (
            "6. 약관의 변경",
            &["본 약관은 관련 법령의 변경이나 서비스 정책에 따라 변경될 수 있으며, 변경 시 서비스 내 공지합니다."],
        ),
        ("7. 문의처", &["서비스 이용 관련 문의: hs@gumyo.net"]),
    ],
};

const STYLE: &str = "
* { margin: 0; padding: 0; box-sizing: border-box; }
body {
    font-family: -apple-system, BlinkMacSystemFont, 'Segoe UI', sans-serif; line-height: 1.8;
    color: #1a1a1a; background: #fafafa; padding: 2rem 1rem;
}
main {
    max-width: 720px; margin: 0 auto; background: #fff; border-radius: 12px; padding: 2.5rem;
    box-shadow: 0 1px 3px rgba(0, 0, 0, 0.08);
}
h1 { font-size: 1.6rem; margin-bottom: 0.5rem; border-bottom: 2px solid #e5e5e5; padding-bottom: 0.75rem; }
h2 { font-size: 1.1rem; margin-top: 1.5rem; margin-bottom: 0.4rem; color: #333; }
p { margin-bottom: 0.8rem; color: #555; }
.updated { font-size: 0.85rem; color: #999; margin-bottom: 2rem; }
hr { border: none; border-top: 1px solid #e5e5e5; margin: 2.5rem 0; }
";

fn document(document: &Document) -> Html {
    html! {
        h1 { (document.title) }
        p.updated { "최종 업데이트: " (document.updated) }
        @for (heading, lines) in document.sections {
            div {
                h2 { (heading) }
                p {
                    @for (index, line) in lines.iter().enumerate() {
                        span {
                            @if index > 0 { br; }
                            (line)
                        }
                    }
                }
            }
        }
    }
}

pub async fn show() -> Html {
    html! {
        (DOCTYPE)
        html lang="ko" {
            head {
                meta charset="UTF-8";
                meta name="viewport" content="width=device-width, initial-scale=1.0";
                title { (PRIVACY.title) " & " (TERMS.title) " - gumyo.net" }
                style { (Html::from_already_escaped_const(STYLE)) }
            }
            body {
                main {
                    (document(&PRIVACY))
                    hr;
                    (document(&TERMS))
                }
            }
        }
    }
}
