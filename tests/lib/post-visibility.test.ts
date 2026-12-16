import { describe, expect, test } from 'bun:test'
import type { SQL } from 'drizzle-orm'
import { QueryBuilder } from 'drizzle-orm/mysql-core'
import { posts } from '../../db/schema'
import {
    POST_LIST_STATUSES,
    POST_STATUSES,
    createHasDraftExpression,
    createLegacyPublishedCondition,
    createNotPublishedCondition,
    createPostStatusCondition,
    createPublicPostCondition,
    createRevisingCondition,
    derivePostStatus,
    formatRevision,
    isPublicPost,
    resolvePublishedAtOnPublish,
    resolvePublishedAtOnUnpublish,
} from '../../lib/post-visibility'

const NOW = new Date('2026-12-16T10:00:00.000Z')
const NOW_BOUND = '2026-12-16 10:00:00.000'
const PAST = new Date('2026-12-01T03:00:00.000Z')
const FUTURE = new Date('2026-12-24T09:00:00.000Z')
const ONE_MS = 1
const DAY_MS = 24 * 60 * 60 * 1000
const MAX_LEAD_DAYS = 366

const toQuery = (condition: SQL | undefined) => new QueryBuilder().select({ postId: posts.postId }).from(posts).where(condition).toSQL()

const draftRow = (publishedAt: Date | null = null) => ({ isPublished: false, publishedAt })
const publishedRow = (publishedAt: Date | null) => ({ isPublished: true, publishedAt })

describe('createPublicPostCondition', () => {
    test('isPublished · isHide · published_at <= now 를 묶고 now 를 JS 시각으로 바인딩한다', () => {
        const query = toQuery(createPublicPostCondition(NOW))

        expect(query.sql).toBe(
            'select `postId` from `posts` where (`posts`.`isPublished` = ? and `posts`.`isHide` = ? and `posts`.`published_at` <= ?)',
        )
        expect(query.params).toEqual([true, false, NOW_BOUND])
    })

    test('SQL NOW() 를 쓰지 않는다', () => {
        expect(toQuery(createPublicPostCondition(NOW)).sql.toLowerCase()).not.toContain('now()')
    })
})

describe('createPostStatusCondition', () => {
    test('상태 목록은 all · published · scheduled · draft · hidden · revising 이다', () => {
        expect([...POST_LIST_STATUSES]).toEqual(['all', 'published', 'scheduled', 'draft', 'hidden', 'revising'])
    })

    test('published 는 공개 조건과 같다', () => {
        expect(toQuery(createPostStatusCondition('published', NOW))).toEqual(toQuery(createPublicPostCondition(NOW)))
    })

    test('scheduled 는 숨기지 않은 발행 글 중 published_at 이 NULL 이거나 now 보다 뒤인 글이다(derivePostStatus 와 같은 판정)', () => {
        const query = toQuery(createPostStatusCondition('scheduled', NOW))

        expect(query.sql).toContain(
            '(`posts`.`isPublished` = ? and `posts`.`isHide` = ? and (`posts`.`published_at` is null or `posts`.`published_at` > ?))',
        )
        expect(query.params).toEqual([true, false, NOW_BOUND])
        expect(derivePostStatus(publishedRow(null), NOW)).toBe('scheduled')
    })

    test('draft 는 isPublished = false 다', () => {
        const query = toQuery(createPostStatusCondition('draft', NOW))

        expect(query.sql).toContain('where `posts`.`isPublished` = ?')
        expect(query.params).toEqual([false])
    })

    test('hidden 은 시각과 무관하게 발행 글 중 숨긴 글이다', () => {
        const query = toQuery(createPostStatusCondition('hidden', NOW))

        expect(query.sql).toContain('(`posts`.`isPublished` = ? and `posts`.`isHide` = ?)')
        expect(query.sql).not.toContain('published_at')
        expect(query.params).toEqual([true, true])
    })

    test('revising 은 post_drafts 행이 있는 글이다', () => {
        const query = toQuery(createPostStatusCondition('revising', NOW))

        expect(query.sql).toContain('exists (select `post_id` from `post_drafts` where `post_drafts`.`post_id` = `posts`.`postId`)')
        expect(query.params).toEqual([])
    })

    test('revising 조건과 hasDraft 선택식은 같은 EXISTS 를 쓰고 hasDraft 는 1 · "1" 을 true 로 읽는다', () => {
        const hasDraft = createHasDraftExpression()

        expect(toQuery(hasDraft)).toEqual(toQuery(createRevisingCondition()))
        expect(toQuery(createPostStatusCondition('revising', NOW))).toEqual(toQuery(createRevisingCondition()))
        expect(hasDraft.decoder.mapFromDriverValue(1)).toBe(true)
        expect(hasDraft.decoder.mapFromDriverValue('1')).toBe(true)
        expect(hasDraft.decoder.mapFromDriverValue(0)).toBe(false)
    })

    test('all 은 조건이 없다', () => {
        expect(createPostStatusCondition('all', NOW)).toBeUndefined()
        expect(toQuery(createPostStatusCondition('all', NOW)).sql).not.toContain('where')
    })
})

describe('createLegacyPublishedCondition', () => {
    test('true 는 숨김 여부와 무관하게 발행 시각이 지난 발행 글이다(예약 글 제외)', () => {
        const query = toQuery(createLegacyPublishedCondition(true, NOW))

        expect(query.sql).toBe('select `postId` from `posts` where (`posts`.`isPublished` = ? and `posts`.`published_at` <= ?)')
        expect(query.params).toEqual([true, NOW_BOUND])
    })

    test('false 는 draft 상태 조건과 같다', () => {
        expect(toQuery(createLegacyPublishedCondition(false, NOW))).toEqual(toQuery(createPostStatusCondition('draft', NOW)))
    })
})

describe('createNotPublishedCondition', () => {
    test('초안 · published_at NULL · 미래 published_at 을 모두 고른다(derivePostStatus 가 published 가 아닌 경우)', () => {
        const query = toQuery(createNotPublishedCondition(NOW))

        expect(query.sql).toBe(
            'select `postId` from `posts` where (`posts`.`isPublished` = ? or `posts`.`published_at` is null or `posts`.`published_at` > ?)',
        )
        expect(query.params).toEqual([false, NOW_BOUND])
    })

    test('SQL NOW() 를 쓰지 않는다', () => {
        expect(toQuery(createNotPublishedCondition(NOW)).sql.toLowerCase()).not.toContain('now()')
    })
})

describe('derivePostStatus', () => {
    test('발행하지 않은 글은 published_at 과 무관하게 draft 다', () => {
        expect(derivePostStatus(draftRow(), NOW)).toBe('draft')
        expect(derivePostStatus(draftRow(PAST), NOW)).toBe('draft')
        expect(derivePostStatus(draftRow(FUTURE), NOW)).toBe('draft')
    })

    test('발행 글의 published_at 이 now 보다 뒤면 scheduled 다', () => {
        expect(derivePostStatus(publishedRow(FUTURE), NOW)).toBe('scheduled')
    })

    test('발행 글의 published_at 이 now 보다 앞이면 published 다', () => {
        expect(derivePostStatus(publishedRow(PAST), NOW)).toBe('published')
    })

    test('경계: published_at == now 이면 published, 1ms 뒤면 scheduled 다', () => {
        expect(derivePostStatus(publishedRow(new Date(NOW.getTime())), NOW)).toBe('published')
        expect(derivePostStatus(publishedRow(new Date(NOW.getTime() + ONE_MS)), NOW)).toBe('scheduled')
    })

    test('파생 상태는 POST_STATUSES 중 하나다', () => {
        const states = [draftRow(), publishedRow(FUTURE), publishedRow(PAST), publishedRow(null)].map((row) => derivePostStatus(row, NOW))

        expect([...POST_STATUSES]).toEqual(['draft', 'scheduled', 'published'])
        expect(states.every((state) => POST_STATUSES.includes(state))).toBe(true)
    })

    test('발행 글의 published_at 이 NULL 이면 published 로 보지 않는다(fail-closed)', () => {
        expect(derivePostStatus(publishedRow(null), NOW)).toBe('scheduled')
    })
})

describe('isPublicPost', () => {
    test('발행 · 공개 시각 도래 · 숨기지 않음이 모두 맞아야 공개다', () => {
        expect(isPublicPost({ ...publishedRow(PAST), isHide: false }, NOW)).toBe(true)
        expect(isPublicPost({ ...publishedRow(NOW), isHide: false }, NOW)).toBe(true)
    })

    test('숨김 · 예약 · 초안 · published_at NULL 은 공개가 아니다', () => {
        expect(isPublicPost({ ...publishedRow(PAST), isHide: true }, NOW)).toBe(false)
        expect(isPublicPost({ ...publishedRow(FUTURE), isHide: false }, NOW)).toBe(false)
        expect(isPublicPost({ ...draftRow(PAST), isHide: false }, NOW)).toBe(false)
        expect(isPublicPost({ ...publishedRow(null), isHide: false }, NOW)).toBe(false)
    })
})

describe('resolvePublishedAtOnPublish (2.1 전이 표)', () => {
    test('없음 → 바로 발행: 입력값을 쓰고, 없으면 now', () => {
        expect(resolvePublishedAtOnPublish({ current: null, requested: FUTURE, now: NOW })).toEqual({ success: true, publishedAt: FUTURE })
        expect(resolvePublishedAtOnPublish({ current: null, now: NOW })).toEqual({ success: true, publishedAt: NOW })
        expect(resolvePublishedAtOnPublish({ current: null, requested: null, now: NOW })).toEqual({ success: true, publishedAt: NOW })
    })

    test('draft → 발행: 입력값이 있으면 그 값(미래면 예약, 과거면 소급)', () => {
        expect(resolvePublishedAtOnPublish({ current: draftRow(), requested: FUTURE, now: NOW })).toEqual({ success: true, publishedAt: FUTURE })
        expect(resolvePublishedAtOnPublish({ current: draftRow(), requested: PAST, now: NOW })).toEqual({ success: true, publishedAt: PAST })
    })

    test('draft → 발행: 입력이 없고 한 번도 공개되지 않았으면 now', () => {
        expect(resolvePublishedAtOnPublish({ current: draftRow(), now: NOW })).toEqual({ success: true, publishedAt: NOW })
    })

    test('draft → 발행: 입력이 없고 예전에 공개됐던 글(기존 값 <= now)이면 기존 값을 유지한다', () => {
        expect(resolvePublishedAtOnPublish({ current: draftRow(PAST), now: NOW })).toEqual({ success: true, publishedAt: PAST })
        expect(resolvePublishedAtOnPublish({ current: draftRow(NOW), now: NOW })).toEqual({ success: true, publishedAt: NOW })
    })

    test('draft → 발행: 예전에 공개됐던 글도 미래 입력이면 예약할 수 있다', () => {
        expect(resolvePublishedAtOnPublish({ current: draftRow(PAST), requested: FUTURE, now: NOW })).toEqual({ success: true, publishedAt: FUTURE })
    })

    test('scheduled → 시각 변경: 입력값', () => {
        const changed = new Date('2027-01-05T00:00:00.000Z')

        expect(resolvePublishedAtOnPublish({ current: publishedRow(FUTURE), requested: changed, now: NOW })).toEqual({
            success: true,
            publishedAt: changed,
        })
        expect(resolvePublishedAtOnPublish({ current: publishedRow(FUTURE), requested: PAST, now: NOW })).toEqual({
            success: true,
            publishedAt: PAST,
        })
    })

    test('scheduled → 지금 발행(시각 없음): now', () => {
        expect(resolvePublishedAtOnPublish({ current: publishedRow(FUTURE), now: NOW })).toEqual({ success: true, publishedAt: NOW })
    })

    test('published → 변경 발행(시각 없음): 기존 값 그대로', () => {
        expect(resolvePublishedAtOnPublish({ current: publishedRow(PAST), now: NOW })).toEqual({ success: true, publishedAt: PAST })
    })

    test('published → 변경 발행: now 이하 입력은 받는다', () => {
        const earlier = new Date('2026-11-20T00:00:00.000Z')

        expect(resolvePublishedAtOnPublish({ current: publishedRow(PAST), requested: earlier, now: NOW })).toEqual({
            success: true,
            publishedAt: earlier,
        })
        expect(resolvePublishedAtOnPublish({ current: publishedRow(PAST), requested: NOW, now: NOW })).toEqual({ success: true, publishedAt: NOW })
    })

    test('published → 변경 발행: 미래 입력은 future_on_published 로 거절한다', () => {
        expect(resolvePublishedAtOnPublish({ current: publishedRow(PAST), requested: FUTURE, now: NOW })).toEqual({
            success: false,
            reason: 'future_on_published',
        })
    })

    test('published_at NULL 인 발행 글(백필 누락)은 공개본으로 보지 않아 now 로 채운다', () => {
        expect(resolvePublishedAtOnPublish({ current: publishedRow(null), now: NOW })).toEqual({ success: true, publishedAt: NOW })
    })

    test('입력 범위: 2000-01-01 이전과 now + 366일 이후는 out_of_range', () => {
        const tooOld = new Date('1999-12-31T23:59:59.000Z')
        const tooFar = new Date(NOW.getTime() + MAX_LEAD_DAYS * DAY_MS + 1000)
        const farthest = new Date(NOW.getTime() + MAX_LEAD_DAYS * DAY_MS)
        const oldest = new Date('2000-01-01T00:00:00.000Z')

        expect(resolvePublishedAtOnPublish({ current: draftRow(), requested: tooOld, now: NOW })).toEqual({ success: false, reason: 'out_of_range' })
        expect(resolvePublishedAtOnPublish({ current: draftRow(), requested: tooFar, now: NOW })).toEqual({ success: false, reason: 'out_of_range' })
        expect(resolvePublishedAtOnPublish({ current: draftRow(), requested: farthest, now: NOW })).toEqual({ success: true, publishedAt: farthest })
        expect(resolvePublishedAtOnPublish({ current: draftRow(), requested: oldest, now: NOW })).toEqual({ success: true, publishedAt: oldest })
    })

    test('새로 정하는 시각은 datetime 정밀도(초)로 내림한다', () => {
        const nowWithMs = new Date('2026-12-16T10:00:00.987Z')
        const requestedWithMs = new Date('2026-12-24T09:00:00.456Z')

        expect(resolvePublishedAtOnPublish({ current: null, now: nowWithMs })).toEqual({ success: true, publishedAt: NOW })
        expect(resolvePublishedAtOnPublish({ current: null, requested: requestedWithMs, now: NOW })).toEqual({ success: true, publishedAt: FUTURE })
    })
})

describe('resolvePublishedAtOnUnpublish (2.1 전이 표)', () => {
    test('scheduled → 예약 취소: 미래 값을 지워 NULL', () => {
        expect(resolvePublishedAtOnUnpublish({ current: publishedRow(FUTURE), now: NOW })).toBeNull()
    })

    test('published → 발행 취소: 첫 공개 시각을 보존한다', () => {
        expect(resolvePublishedAtOnUnpublish({ current: publishedRow(PAST), now: NOW })).toEqual(PAST)
        expect(resolvePublishedAtOnUnpublish({ current: publishedRow(NOW), now: NOW })).toEqual(NOW)
    })

    test('이미 draft 면 그대로 둔다', () => {
        expect(resolvePublishedAtOnUnpublish({ current: draftRow(), now: NOW })).toBeNull()
        expect(resolvePublishedAtOnUnpublish({ current: draftRow(PAST), now: NOW })).toEqual(PAST)
    })
})

describe('formatRevision', () => {
    test('"{posts.revision}.{post_drafts.revision 또는 0}" 형식이다', () => {
        expect(formatRevision(3, null)).toBe('3.0')
        expect(formatRevision(3, 5)).toBe('3.5')
        expect(formatRevision(0, 0)).toBe('0.0')
    })
})
