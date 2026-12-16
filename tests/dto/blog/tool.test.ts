import { describe, expect, test } from 'bun:test'
import { siteToolResponseSchema } from '../../../dto/blog/tool'
import { SITE_TOOL_ICONS } from '../../../lib/site-tool-icon'

const VALID_TOOL = { id: 1, slug: 'storage', label: '스토리지', href: 'https://storage.gumyo.net', icon: 'box', sortOrder: 10 }

describe('siteToolResponseSchema', () => {
    test('공개 TOOLS 한 항목을 통과시킨다', () => {
        expect(siteToolResponseSchema.parse(VALID_TOOL)).toEqual(VALID_TOOL)
    })

    test('허용 목록의 아이콘 22개를 모두 받는다', () => {
        expect(SITE_TOOL_ICONS).toHaveLength(22)
        for (const icon of SITE_TOOL_ICONS) expect(siteToolResponseSchema.parse({ ...VALID_TOOL, icon }).icon).toBe(icon)
    })

    test.each(['rocket', 'Box', 'BoxIcon', ''])('허용 목록 밖의 아이콘(%s)은 거부한다', (icon) => {
        expect(() => siteToolResponseSchema.parse({ ...VALID_TOOL, icon })).toThrow()
    })

    test.each(['javascript:alert(1)', 'http://storage.gumyo.net', 'ftp://storage.gumyo.net', '//storage.gumyo.net', '/relative'])(
        'https 가 아닌 href(%s)는 거부한다',
        (href) => {
            expect(() => siteToolResponseSchema.parse({ ...VALID_TOOL, href })).toThrow()
        },
    )

    test('DB 행의 다른 키(isHide · 시각)는 응답에서 뺀다', () => {
        const parsed = siteToolResponseSchema.parse({ ...VALID_TOOL, isHide: false, createdAt: new Date() })

        expect(Object.keys(parsed)).toEqual(['id', 'slug', 'label', 'href', 'icon', 'sortOrder'])
    })
})
