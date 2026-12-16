import { describe, expect, test } from 'bun:test'
import {
    adminSiteLinkResponseSchemas,
    siteLinkReplaceSchema,
    siteLinkResponseSchemas,
    SITE_LINK_SECTION_MAX_COUNT,
} from '../../../dto/blog/site-link'

const VALID_LINK = { id: null, label: '깃허브', href: 'https://github.com/B-HS', icon: 'github', isHide: false }
const VALID_REQUEST = { version: 'v1', about: [VALID_LINK], tools: [] }

describe('siteLinkReplaceSchema', () => {
    test('빈 배열과 id null 을 받고 label · href 를 trim 한다', () => {
        const parsed = siteLinkReplaceSchema.parse({
            version: 'v1',
            about: [{ ...VALID_LINK, label: '  깃허브  ', href: ' https://github.com/B-HS ' }],
            tools: [],
        })

        expect(parsed.about[0]).toEqual(VALID_LINK)
        expect(parsed.tools).toEqual([])
    })

    test('mailto 는 about 에서만 받는다', () => {
        const email = { ...VALID_LINK, href: 'mailto:hs@gumyo.net', icon: 'mail' }

        expect(siteLinkReplaceSchema.safeParse({ ...VALID_REQUEST, about: [email] }).success).toBe(true)
        expect(siteLinkReplaceSchema.safeParse({ ...VALID_REQUEST, tools: [email] }).success).toBe(false)
    })

    test.each([
        'http://x.example.com',
        'javascript:alert(1)',
        '/relative',
        'mailto:',
        'mailto:not-an-email',
        `https://x.example.com/${'a'.repeat(500)}`,
    ])('허용하지 않는 href(%s)는 거부한다', (href) => {
        expect(siteLinkReplaceSchema.safeParse({ ...VALID_REQUEST, about: [{ ...VALID_LINK, href }] }).success).toBe(false)
    })

    test('label 은 trim 뒤 1 ~ 100자다', () => {
        const parse = (label: string) => siteLinkReplaceSchema.safeParse({ ...VALID_REQUEST, about: [{ ...VALID_LINK, label }] }).success

        expect(parse('   ')).toBe(false)
        expect(parse('a'.repeat(100))).toBe(true)
        expect(parse('a'.repeat(101))).toBe(false)
    })

    test('구역마다 30개까지만 받는다', () => {
        const links = (count: number) => Array.from({ length: count }, () => VALID_LINK)

        expect(SITE_LINK_SECTION_MAX_COUNT).toBe(30)
        expect(siteLinkReplaceSchema.safeParse({ ...VALID_REQUEST, about: links(30), tools: links(30) }).success).toBe(true)
        expect(siteLinkReplaceSchema.safeParse({ ...VALID_REQUEST, about: links(31) }).success).toBe(false)
        expect(siteLinkReplaceSchema.safeParse({ ...VALID_REQUEST, tools: links(31) }).success).toBe(false)
    })

    test('허용 목록 밖 아이콘 · 빠진 version · 0 이하 id 는 거부한다', () => {
        expect(siteLinkReplaceSchema.safeParse({ ...VALID_REQUEST, about: [{ ...VALID_LINK, icon: 'rocket' }] }).success).toBe(false)
        expect(siteLinkReplaceSchema.safeParse({ about: [], tools: [] }).success).toBe(false)
        expect(siteLinkReplaceSchema.safeParse({ ...VALID_REQUEST, about: [{ ...VALID_LINK, id: 0 }] }).success).toBe(false)
    })
})

describe('siteLinkResponseSchemas', () => {
    const row = { id: 1, slug: 'email', label: '이메일', href: 'mailto:hs@gumyo.net', icon: 'mail', sortOrder: 10, isHide: true }

    test('about 은 mailto 를 통과시키고 tools 는 거부한다', () => {
        expect(siteLinkResponseSchemas.about.safeParse(row).success).toBe(true)
        expect(siteLinkResponseSchemas.tools.safeParse(row).success).toBe(false)
    })

    test('공개 응답은 isHide 를 빼고 관리자 응답은 싣는다', () => {
        expect(Object.keys(siteLinkResponseSchemas.about.parse(row))).toEqual(['id', 'slug', 'label', 'href', 'icon', 'sortOrder'])
        expect(adminSiteLinkResponseSchemas.about.parse(row).isHide).toBe(true)
    })
})
