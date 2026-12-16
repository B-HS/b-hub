import { describe, expect, test } from 'bun:test'
import {
    postListQuerySchema,
    postFeedQuerySchema,
    postCreateSchema,
    postUpdateSchema,
    postIdParamSchema,
    postContentSchema,
    postDraftSaveSchema,
    postPublishSchema,
    postUnpublishSchema,
    POST_DESCRIPTION_MAX_LENGTH,
    POST_TAG_IDS_MAX_COUNT,
    POST_TITLE_MAX_LENGTH,
} from '../../../dto/blog/post'

const LEGACY_POST_BODY = { title: 'Test Post', description: 'Content', categoryId: 1, tagIds: [1, 2], isPublished: true }

const CONTENT_BODY = { title: '', description: '', categoryId: null, tagIds: [], isNotice: false, isHide: false, isComment: true }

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

    test('제목이 255자를 초과하면 실패한다', () => {
        expect(() =>
            postCreateSchema.parse({
                title: 'a'.repeat(256),
                description: 'Content',
                categoryId: 1,
            }),
        ).toThrow()
    })

    test('옛 bblog 의 요청 본문(title · description · categoryId · tagIds · isPublished)은 그대로 유효하다', () => {
        expect(postCreateSchema.parse(LEGACY_POST_BODY)).toEqual(LEGACY_POST_BODY)
        expect(postCreateSchema.parse({ ...LEGACY_POST_BODY, isPublished: false }).isPublished).toBe(false)
    })

    test('초안은 느슨하게 받는다: 빈 본문 · 제목 · 카테고리 없음 · 빈 문자열을 허용한다', () => {
        expect(postCreateSchema.parse({})).toEqual({ tagIds: [], isPublished: false })
        expect(postCreateSchema.parse({ title: '', description: '', categoryId: null }).categoryId).toBeNull()
    })

    test('본문은 300,000자까지, 태그는 50개까지 받는다', () => {
        expect(POST_TITLE_MAX_LENGTH).toBe(255)
        expect(POST_DESCRIPTION_MAX_LENGTH).toBe(300_000)
        expect(POST_TAG_IDS_MAX_COUNT).toBe(50)
        expect(postCreateSchema.parse({ description: 'a'.repeat(POST_DESCRIPTION_MAX_LENGTH) }).description).toHaveLength(POST_DESCRIPTION_MAX_LENGTH)
        expect(() => postCreateSchema.parse({ description: 'a'.repeat(POST_DESCRIPTION_MAX_LENGTH + 1) })).toThrow()
        const tagIds = Array.from({ length: POST_TAG_IDS_MAX_COUNT + 1 }, (_, index) => index + 1)
        expect(postCreateSchema.parse({ tagIds: tagIds.slice(1) }).tagIds).toHaveLength(POST_TAG_IDS_MAX_COUNT)
        expect(() => postCreateSchema.parse({ tagIds })).toThrow()
    })

    test('플래그는 선택이고 주지 않으면 키가 없다(서비스가 DB 기본값을 채움)', () => {
        const result = postCreateSchema.parse({ isNotice: true, isComment: false })
        expect(result.isNotice).toBe(true)
        expect(result.isComment).toBe(false)
        expect('isHide' in result).toBe(false)
    })

    test('publishedAt 은 오프셋이 있는 ISO 문자열만 받아 Date 로 바꾸고 null 도 받는다', () => {
        expect(postCreateSchema.parse({ publishedAt: '2026-12-20T10:00:00+09:00' }).publishedAt).toEqual(new Date('2026-12-20T01:00:00Z'))
        expect(postCreateSchema.parse({ publishedAt: '2026-12-20T01:00:00.000Z' }).publishedAt).toEqual(new Date('2026-12-20T01:00:00Z'))
        expect(postCreateSchema.parse({ publishedAt: null }).publishedAt).toBeNull()
        expect(() => postCreateSchema.parse({ publishedAt: '2026-12-20T10:00:00' })).toThrow()
        expect(() => postCreateSchema.parse({ publishedAt: '2026-12-20' })).toThrow()
    })

    test('categoryId 는 양의 정수 또는 null 이다', () => {
        expect(() => postCreateSchema.parse({ categoryId: 0 })).toThrow()
        expect(() => postCreateSchema.parse({ categoryId: '1' })).toThrow()
    })
})

describe('postUpdateSchema', () => {
    test('레거시 수정의 tagIds 도 다른 쓰기 DTO 와 같이 50개까지다', () => {
        const tagIds = Array.from({ length: POST_TAG_IDS_MAX_COUNT + 1 }, (_, index) => index + 1)

        expect(postUpdateSchema.parse({ tagIds: tagIds.slice(1) }).tagIds).toHaveLength(POST_TAG_IDS_MAX_COUNT)
        expect(() => postUpdateSchema.parse({ tagIds })).toThrow()
    })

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

    test('필드별 검증은 옛 규칙 그대로다: 빈 제목 · 빈 본문 · null 카테고리는 실패한다', () => {
        expect(() => postUpdateSchema.parse({ title: '' })).toThrow()
        expect(() => postUpdateSchema.parse({ description: '' })).toThrow()
        expect(() => postUpdateSchema.parse({ categoryId: null })).toThrow()
        expect(() => postUpdateSchema.parse({ title: 'a'.repeat(256) })).toThrow()
    })

    test('옛 bblog 의 요청 본문은 그대로 유효하다', () => {
        expect(postUpdateSchema.parse(LEGACY_POST_BODY)).toEqual(LEGACY_POST_BODY)
        expect(postUpdateSchema.parse({ ...LEGACY_POST_BODY, isPublished: false }).isPublished).toBe(false)
    })

    test('revision · publishedAt 을 선택으로 받는다', () => {
        const result = postUpdateSchema.parse({ revision: '3.0', publishedAt: '2026-12-20T10:00:00+09:00' })
        expect(result.revision).toBe('3.0')
        expect(result.publishedAt).toEqual(new Date('2026-12-20T01:00:00Z'))
        expect(postUpdateSchema.parse({ isHide: true })).toEqual({ isHide: true })
    })
})

describe('postContentSchema · postDraftSaveSchema', () => {
    test('작업 내용은 모든 필드가 필요하고 값은 느슨하게 받는다', () => {
        expect(postContentSchema.parse(CONTENT_BODY)).toEqual(CONTENT_BODY)
        expect(() => postContentSchema.parse({ ...CONTENT_BODY, isNotice: undefined })).toThrow()
        expect(() => postContentSchema.parse({ ...CONTENT_BODY, categoryId: undefined })).toThrow()
    })

    test('임시저장은 내용과 revision 을 받고 force 기본값은 false 다', () => {
        const result = postDraftSaveSchema.parse({ ...CONTENT_BODY, revision: '3.1' })
        expect(result).toEqual({ ...CONTENT_BODY, revision: '3.1', force: false })
        expect(postDraftSaveSchema.parse({ ...CONTENT_BODY, revision: '3.1', force: true }).force).toBe(true)
    })

    test('revision 이 없으면 실패한다', () => {
        expect(() => postDraftSaveSchema.parse(CONTENT_BODY)).toThrow()
    })

    test('임시저장도 길이 상한은 지킨다', () => {
        expect(() => postDraftSaveSchema.parse({ ...CONTENT_BODY, revision: '0.0', title: 'a'.repeat(256) })).toThrow()
        expect(() =>
            postDraftSaveSchema.parse({ ...CONTENT_BODY, revision: '0.0', tagIds: Array.from({ length: 51 }, (_, index) => index + 1) }),
        ).toThrow()
    })
})

describe('postPublishSchema · postUnpublishSchema', () => {
    test('발행은 content · revision 을 받고 publishedAt 은 선택이다', () => {
        const result = postPublishSchema.parse({ content: CONTENT_BODY, revision: '2.0', publishedAt: '2026-12-24T09:00:00+09:00' })
        expect(result).toEqual({ content: CONTENT_BODY, revision: '2.0', force: false, publishedAt: new Date('2026-12-24T00:00:00Z') })
        expect(postPublishSchema.parse({ content: CONTENT_BODY, revision: '2.0' }).publishedAt).toBeUndefined()
        expect(postPublishSchema.parse({ content: CONTENT_BODY, revision: '2.0', publishedAt: null }).publishedAt).toBeNull()
    })

    test('발행은 content · revision 이 없으면 실패한다', () => {
        expect(() => postPublishSchema.parse({ revision: '2.0' })).toThrow()
        expect(() => postPublishSchema.parse({ content: CONTENT_BODY })).toThrow()
    })

    test('발행 취소는 content · revision 을 받는다', () => {
        expect(postUnpublishSchema.parse({ content: CONTENT_BODY, revision: '2.0' })).toEqual({
            content: CONTENT_BODY,
            revision: '2.0',
            force: false,
        })
        expect(() => postUnpublishSchema.parse({ content: CONTENT_BODY })).toThrow()
    })
})
