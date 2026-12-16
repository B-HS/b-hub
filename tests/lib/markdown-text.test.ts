import { describe, expect, test } from 'bun:test'
import { EXCERPT_MAX_LENGTH, READING_CHARS_PER_MINUTE, countReadingMinutes, createExcerpt, stripMarkdown } from '../../lib/markdown-text'
import { MOCKUP_POST_36_BODY, MOCKUP_POST_41_BODY } from './markdown-text.fixture'

const MOCKUP_POST_41_EXCERPT =
    '글 상세 페이지를 30일 ISR 로 캐시하고 있었다. 그런데 댓글 기능을 서버로 옮기면서 cookies() 를 읽는 fetch 한 줄이 들어갔고, 그날 이후 모든 글 요청이 서버에서 새로 렌더되었다. 코드에는 revalidate 설정이 그대로 남아 있었는데도 말이다. 원인을 찾는 데 하루, 고치는 데 반나절이 걸렸고 그 사이 방문자는 매번 서버가 처음부터…'
const MOCKUP_POST_36_EXCERPT =
    'Server Action 은 함수처럼 보이지만 실제로는 누구나 호출할 수 있는 공개 POST 엔드포인트다. 폼 안에서만 쓰인다고 생각해서 권한 검사를 빼먹으면, 화면에 버튼이 없어도 직접 요청을 보내 실행할 수 있다. 액션 안에서 해야 할 일은 두 가지다. 먼저 세션을 읽어 호출한 사람이 이 일을 할 수 있는지 확인하고, 그다음 받은 입력을 스키마로 다시…'

describe('시안 fixture 와 같은 결과', () => {
    test('41번 글(긴 본문)의 요약과 읽는 시간이 시안과 같다', () => {
        expect(createExcerpt(MOCKUP_POST_41_BODY)).toBe(MOCKUP_POST_41_EXCERPT)
        expect(countReadingMinutes(MOCKUP_POST_41_BODY)).toBe(7)
    })

    test('36번 글(짧은 본문)의 요약과 읽는 시간이 시안과 같다', () => {
        expect(createExcerpt(MOCKUP_POST_36_BODY)).toBe(MOCKUP_POST_36_EXCERPT)
        expect(countReadingMinutes(MOCKUP_POST_36_BODY)).toBe(1)
    })
})

describe('상수', () => {
    test('요약 길이 200자, 분당 500자다', () => {
        expect(EXCERPT_MAX_LENGTH).toBe(200)
        expect(READING_CHARS_PER_MINUTE).toBe(500)
    })
})

describe('stripMarkdown', () => {
    test('코드 펜스 · 이미지 · URL · HTML 태그를 지우고 링크는 글자만 남긴다', () => {
        const markdown = [
            '앞 문단',
            '```ts\nconst hidden = 1\n```',
            '![그림 설명](https://blogimg.gumyo.net/a.webp)',
            '[링크 글자](https://example.com) 와 https://bare.example.com/path 주소',
            '<span>태그</span> 안 글자',
        ].join('\n\n')

        expect(stripMarkdown(markdown)).toBe('앞 문단 링크 글자 와 주소 태그 안 글자')
    })

    test('제목 · 인용 · 목록 · 할 일 표시와 강조 · 취소선 · 인라인 코드 · 표 구분선을 지운다', () => {
        const markdown = ['## 제목', '> 인용', '- 항목 하나', '1. 번호 항목', '- [x] 끝낸 일', '**굵게** ~~취소~~ `코드`', '| 칸 | 칸2 |'].join('\n')

        expect(stripMarkdown(markdown)).toBe('제목 인용 항목 하나 번호 항목 끝낸 일 굵게 취소 코드 칸 칸2')
    })

    test('구분선 · 표 정렬 행 · 밑줄 제목 표시를 지우고 본문의 하이픈은 남긴다', () => {
        const markdown = ['---', '발단', '제목', '-----', '| 칸 | 칸2 |', '| --- | :---: |', '| 가 | 나 |', '___', '***', 'a --- b', 'CI-CD'].join(
            '\r\n',
        )

        expect(stripMarkdown(markdown)).toBe('발단 제목 칸 칸2 가 나 a --- b CI-CD')
    })

    test('폭 없는 공백을 지우고, 그 문자만 있는 앞머리가 빈칸으로 남지 않는다', () => {
        expect(stripMarkdown('\u200b (앞 문장) \u200b \u200b\u200b 2022\u2060년\ufeff 12월')).toBe('(앞 문장) 2022년 12월')
        expect(stripMarkdown('\u200b---\n본문')).toBe('본문')
    })

    test('연속 공백을 하나로 줄이고 앞뒤 공백을 없앤다', () => {
        expect(stripMarkdown('  가\n\n\n나\t\t다  ')).toBe('가 나 다')
    })
})

describe('createExcerpt', () => {
    test('200자 이하면 말줄임표 없이 그대로 준다', () => {
        const markdown = '가'.repeat(EXCERPT_MAX_LENGTH)

        expect(createExcerpt(markdown)).toBe(markdown)
    })

    test('200자를 넘으면 앞 200자 뒤 공백을 지우고 말줄임표를 붙인다', () => {
        const markdown = `${'가'.repeat(EXCERPT_MAX_LENGTH - 1)} 나다라`

        expect(createExcerpt(markdown)).toBe(`${'가'.repeat(EXCERPT_MAX_LENGTH - 1)}…`)
    })

    test('빈 본문은 빈 문자열이다', () => {
        expect(createExcerpt('')).toBe('')
    })
})

describe('countReadingMinutes', () => {
    test('빈 본문도 최소 1분이다', () => {
        expect(countReadingMinutes('')).toBe(1)
    })

    test('공백을 뺀 글자 수를 500 으로 나눠 올림한다', () => {
        expect(countReadingMinutes('가'.repeat(READING_CHARS_PER_MINUTE))).toBe(1)
        expect(countReadingMinutes('가'.repeat(READING_CHARS_PER_MINUTE + 1))).toBe(2)
        expect(countReadingMinutes(`${'가 '.repeat(READING_CHARS_PER_MINUTE)}`)).toBe(1)
    })

    test('코드 펜스와 URL 은 글자 수에 넣지 않는다', () => {
        const code = `\`\`\`ts\n${'x'.repeat(READING_CHARS_PER_MINUTE * 3)}\n\`\`\``
        const url = `https://example.com/${'y'.repeat(READING_CHARS_PER_MINUTE * 3)}`

        expect(countReadingMinutes(`${'가'.repeat(10)}\n\n${code}\n\n${url}`)).toBe(1)
    })
})
