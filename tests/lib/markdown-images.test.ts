import { describe, expect, test } from 'bun:test'
import { extractMarkdownImageUrls, toR2Key } from '../../lib/markdown-images'

const PUBLIC_BASE_URL = 'https://blogimg.gumyo.net'
const IMAGE_A = `${PUBLIC_BASE_URL}/3f7d6f2c-1a2b-4c3d-8e9f-0a1b2c3d4e5f.webp`
const IMAGE_B = `${PUBLIC_BASE_URL}/9c1e0b74-55aa-4b1c-9d2e-7f6a5b4c3d2e.webp`
const IMAGE_C = `${PUBLIC_BASE_URL}/blog/0a1b2c3d-1111-2222-3333-444455556666.webp`

describe('extractMarkdownImageUrls', () => {
    test('마크다운 이미지의 주소를 뽑는다', () => {
        expect(extractMarkdownImageUrls(`본문\n\n![사진 설명](${IMAGE_A})\n\n끝`)).toEqual([IMAGE_A])
    })

    test('제목이 붙은 마크다운 이미지에서 주소만 뽑는다', () => {
        const markdown = [`![큰따옴표](${IMAGE_A} "제목")`, `![작은따옴표](${IMAGE_B} '제목')`, `![괄호](${IMAGE_C} (제목))`].join('\n')

        expect(extractMarkdownImageUrls(markdown)).toEqual([IMAGE_A, IMAGE_B, IMAGE_C])
    })

    test('꺾쇠로 감싼 주소와 alt 의 크기 문법을 처리한다', () => {
        expect(extractMarkdownImageUrls(`![설명 {height:360}](<${IMAGE_A}>)`)).toEqual([IMAGE_A])
    })

    test('<img> 태그의 src 를 따옴표 종류와 상관없이 뽑는다', () => {
        const markdown = [
            `<img src="${IMAGE_A}" alt="큰따옴표" />`,
            `<IMG alt='작은따옴표' SRC='${IMAGE_B}'>`,
            `<img width=320 src=${IMAGE_C}>`,
        ].join('\n')

        expect(extractMarkdownImageUrls(markdown)).toEqual([IMAGE_A, IMAGE_B, IMAGE_C])
    })

    test('마크다운과 <img> 가 섞여 있으면 본문에 나온 순서를 지킨다', () => {
        const markdown = `<img src="${IMAGE_B}">\n\n![첫째](${IMAGE_A})\n\n<img src="${IMAGE_C}">`

        expect(extractMarkdownImageUrls(markdown)).toEqual([IMAGE_B, IMAGE_A, IMAGE_C])
    })

    test('같은 주소는 한 번만 준다', () => {
        expect(extractMarkdownImageUrls(`![하나](${IMAGE_A})\n![둘](${IMAGE_A})\n<img src="${IMAGE_A}">`)).toEqual([IMAGE_A])
    })

    test('일반 링크는 이미지로 보지 않는다', () => {
        expect(extractMarkdownImageUrls(`[링크](${IMAGE_A}) 와 ${IMAGE_B}`)).toEqual([])
    })

    test('코드 펜스 안의 이미지 문법은 무시한다', () => {
        const markdown = `\`\`\`md\n![예시](${IMAGE_A})\n<img src="${IMAGE_B}">\n\`\`\`\n\n![진짜](${IMAGE_C})`

        expect(extractMarkdownImageUrls(markdown)).toEqual([IMAGE_C])
    })

    test('빈 src 와 이미지가 없는 본문은 빈 배열이다', () => {
        expect(extractMarkdownImageUrls('<img src="">')).toEqual([])
        expect(extractMarkdownImageUrls('이미지 없는 글')).toEqual([])
    })
})

describe('toR2Key', () => {
    test('공개 접두를 떼어 r2 키를 만든다', () => {
        expect(toR2Key(IMAGE_A, PUBLIC_BASE_URL)).toBe('3f7d6f2c-1a2b-4c3d-8e9f-0a1b2c3d4e5f.webp')
    })

    test('하위 경로가 있는 레거시 키도 그대로 준다', () => {
        expect(toR2Key(IMAGE_C, PUBLIC_BASE_URL)).toBe('blog/0a1b2c3d-1111-2222-3333-444455556666.webp')
    })

    test('공개 접두 끝의 슬래시 유무와 쿼리 · 해시에 상관없이 같은 키다', () => {
        expect(toR2Key(`${IMAGE_A}?v=2#top`, `${PUBLIC_BASE_URL}/`)).toBe('3f7d6f2c-1a2b-4c3d-8e9f-0a1b2c3d4e5f.webp')
    })

    test('공개 접두에 경로가 있으면 그 경로 아래만 키로 본다', () => {
        expect(toR2Key('https://cdn.test/assets/a.webp', 'https://cdn.test/assets')).toBe('a.webp')
        expect(toR2Key('https://cdn.test/other/a.webp', 'https://cdn.test/assets')).toBeNull()
    })

    test('다른 호스트 · 상대 경로 · 잘못된 주소는 null 이다', () => {
        expect(toR2Key('https://images.example.com/a.webp', PUBLIC_BASE_URL)).toBeNull()
        expect(toR2Key('/fixtures/post/build-output-diff.svg', PUBLIC_BASE_URL)).toBeNull()
        expect(toR2Key('not a url', PUBLIC_BASE_URL)).toBeNull()
    })

    test('공개 접두 자체만 있으면 키가 없어 null 이다', () => {
        expect(toR2Key(`${PUBLIC_BASE_URL}/`, PUBLIC_BASE_URL)).toBeNull()
    })
})
