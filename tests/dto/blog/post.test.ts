import { describe, expect, test } from 'bun:test'
import { postListQuerySchema, postFeedQuerySchema, postCreateSchema, postUpdateSchema, postIdParamSchema } from '../../../dto/blog/post'

describe('postListQuerySchema', () => {
    test('기본값을 적용한다', () => {
        const result = postListQuerySchema.parse({})
        expect(result.page).toBe(1)
        expect(result.limit).toBe(20)
    })

    test('커스텀 값을 파싱한다', () => {
        const result = postListQuerySchema.parse({
            page: '2',
            limit: '10',
            keyword: 'test',
        })
        expect(result.page).toBe(2)
        expect(result.limit).toBe(10)
        expect(result.keyword).toBe('test')
    })

    test('categoryId 필터를 파싱한다', () => {
        const result = postListQuerySchema.parse({ categoryId: '3' })
        expect(result.categoryId).toBe(3)
    })

    test('tagId 필터를 파싱한다', () => {
        const result = postListQuerySchema.parse({ tagId: '5' })
        expect(result.tagId).toBe(5)
    })

    test('boolean 필터를 파싱한다', () => {
        const result = postListQuerySchema.parse({
            isPublished: 'true',
            isHide: 'false',
        })
        expect(result.isPublished).toBe(true)
        expect(result.isHide).toBe(false)
    })

    test('limit 최대값을 제한한다', () => {
        expect(() => postListQuerySchema.parse({ limit: '101' })).toThrow()
    })

    test('page는 양수여야 한다', () => {
        expect(() => postListQuerySchema.parse({ page: '0' })).toThrow()
    })

    test('view · tagMatch 기본값은 full · any 이고 status 는 없다', () => {
        const result = postListQuerySchema.parse({})
        expect(result.view).toBe('full')
        expect(result.tagMatch).toBe('any')
        expect(result.status).toBeUndefined()
        expect(result.tagIds).toBeUndefined()
    })

    test('view · tagMatch 는 정해진 값만 받는다', () => {
        expect(postListQuerySchema.parse({ view: 'summary', tagMatch: 'all' })).toMatchObject({ view: 'summary', tagMatch: 'all' })
        expect(() => postListQuerySchema.parse({ view: 'compact' })).toThrow()
        expect(() => postListQuerySchema.parse({ tagMatch: 'none' })).toThrow()
    })

    test('tagIds 는 콤마 구분 문자열을 양의 정수 배열로 바꾼다', () => {
        expect(postListQuerySchema.parse({ tagIds: '3,7' }).tagIds).toEqual([3, 7])
        expect(postListQuerySchema.parse({ tagIds: ' 3 , 7 ,' }).tagIds).toEqual([3, 7])
        expect(postListQuerySchema.parse({ tagIds: ['3', '7,9'] }).tagIds).toEqual([3, 7, 9])
        expect(postListQuerySchema.parse({ tagIds: '' }).tagIds).toEqual([])
    })

    test('tagIds 는 정수가 아니거나 0 이하이거나 10개를 넘으면 실패한다', () => {
        expect(() => postListQuerySchema.parse({ tagIds: '3,a' })).toThrow()
        expect(() => postListQuerySchema.parse({ tagIds: '0' })).toThrow()
        expect(() => postListQuerySchema.parse({ tagIds: '1.5' })).toThrow()
        expect(() => postListQuerySchema.parse({ tagIds: Array.from({ length: 11 }, (_, index) => index + 1).join(',') })).toThrow()
        expect(postListQuerySchema.parse({ tagIds: Array.from({ length: 10 }, (_, index) => index + 1).join(',') }).tagIds).toHaveLength(10)
    })

    test('status 는 admin 상태 필터 값만 받는다', () => {
        for (const status of ['all', 'published', 'scheduled', 'draft', 'hidden', 'revising']) {
            expect(postListQuerySchema.parse({ status }).status).toBe(status as never)
        }
        expect(() => postListQuerySchema.parse({ status: 'public' })).toThrow()
    })

    test('keyword 는 앞뒤 공백을 자르고 100자까지 받는다', () => {
        expect(postListQuerySchema.parse({ keyword: '  next  ' }).keyword).toBe('next')
        expect(postListQuerySchema.parse({ keyword: '   ' }).keyword).toBe('')
        expect(postListQuerySchema.parse({ keyword: 'a'.repeat(100) }).keyword).toHaveLength(100)
        expect(() => postListQuerySchema.parse({ keyword: 'a'.repeat(101) })).toThrow()
    })

    test('옛 bblog 의 쿼리(page · limit · isPublished · isHide · isNotice · tagId)는 그대로 유효하다', () => {
        const result = postListQuerySchema.parse({ page: '1', limit: '100', isPublished: 'true', isHide: 'false', isNotice: 'true', tagId: '4' })
        expect(result).toMatchObject({ page: 1, limit: 100, isPublished: true, isHide: false, isNotice: true, tagId: 4, view: 'full' })
    })
})

describe('postFeedQuerySchema', () => {
    test('limit 기본값은 5000 이다', () => {
        expect(postFeedQuerySchema.parse({}).limit).toBe(5000)
    })

    test('limit 은 1 ~ 5000 이다', () => {
        expect(postFeedQuerySchema.parse({ limit: '1' }).limit).toBe(1)
        expect(postFeedQuerySchema.parse({ limit: '5000' }).limit).toBe(5000)
        expect(() => postFeedQuerySchema.parse({ limit: '0' })).toThrow()
        expect(() => postFeedQuerySchema.parse({ limit: '5001' })).toThrow()
    })
})

describe('postIdParamSchema', () => {
    test('유효한 ID를 파싱한다', () => {
        const result = postIdParamSchema.parse({ id: '42' })
        expect(result.id).toBe(42)
    })

    test('음수 ID는 실패한다', () => {
        expect(() => postIdParamSchema.parse({ id: '-1' })).toThrow()
    })
})

describe('postCreateSchema', () => {
    test('유효한 데이터를 파싱한다', () => {
        const result = postCreateSchema.parse({
            title: 'Test Post',
            description: 'Content',
            categoryId: 1,
            tagIds: [1, 2],
            isPublished: true,
        })
        expect(result.title).toBe('Test Post')
        expect(result.tagIds).toEqual([1, 2])
    })

    test('기본값을 적용한다', () => {
        const result = postCreateSchema.parse({
            title: 'Test',
            description: 'Content',
            categoryId: 1,
        })
        expect(result.tagIds).toEqual([])
        expect(result.isPublished).toBe(false)
    })

    test('제목이 없으면 실패한다', () => {
        expect(() => postCreateSchema.parse({ description: 'Content', categoryId: 1 })).toThrow()
    })

    test('제목이 255자를 초과하면 실패한다', () => {
        expect(() =>
            postCreateSchema.parse({
                title: 'a'.repeat(256),
                description: 'Content',
                categoryId: 1,
            }),
        ).toThrow()
    })

    test('categoryId가 없으면 실패한다', () => {
        expect(() => postCreateSchema.parse({ title: 'Test', description: 'Content' })).toThrow()
    })
})

describe('postUpdateSchema', () => {
    test('부분 업데이트를 파싱한다', () => {
        const result = postUpdateSchema.parse({ title: 'Updated' })
        expect(result.title).toBe('Updated')
        expect(result.description).toBeUndefined()
    })

    test('빈 객체를 파싱한다', () => {
        const result = postUpdateSchema.parse({})
        expect(result.title).toBeUndefined()
    })

    test('모든 필드를 파싱한다', () => {
        const result = postUpdateSchema.parse({
            title: 'Updated',
            description: 'New content',
            categoryId: 2,
            tagIds: [3],
            isPublished: true,
            isHide: false,
            isNotice: true,
            isComment: false,
        })
        expect(result.isNotice).toBe(true)
        expect(result.isComment).toBe(false)
    })
})
