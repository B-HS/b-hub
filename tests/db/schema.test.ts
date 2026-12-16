import { describe, expect, test } from 'bun:test'
import { getTableConfig } from 'drizzle-orm/mysql-core'
import type { MySqlTable } from 'drizzle-orm/mysql-core'
import {
    calendarEvent,
    calendarSubscription,
    comments,
    imageAssets,
    logEvents,
    mailMessages,
    mailSyncLogs,
    messages,
    postDrafts,
    posts,
    resumes,
    siteTools,
    weatherApiLog,
} from '../../db/schema'

const indexNames = (table: MySqlTable) => getTableConfig(table).indexes.map((idx) => idx.config.name)

const columnOf = (table: MySqlTable, name: string) => getTableConfig(table).columns.find((column) => column.name === name)

const foreignKeysOf = (table: MySqlTable) =>
    getTableConfig(table).foreignKeys.map((fk) => {
        const reference = fk.reference()
        return {
            columns: reference.columns.map((column) => column.name),
            foreignTable: getTableConfig(reference.foreignTable).name,
            foreignColumns: reference.foreignColumns.map((column) => column.name),
            onDelete: fk.onDelete,
        }
    })

const uniqueConstraintColumns = (table: MySqlTable, name: string) => {
    const found = getTableConfig(table).uniqueConstraints.find((uq) => uq.name === name)
    if (!found) return null
    return found.columns.map((column) => column.name)
}

const indexColumns = (table: MySqlTable, name: string) => {
    const found = getTableConfig(table).indexes.find((idx) => idx.config.name === name)
    if (!found) return null
    return found.config.columns.map((column) => ('name' in column ? column.name : ''))
}

const uniqueConstraintNames = (table: MySqlTable) => getTableConfig(table).uniqueConstraints.map((uq) => uq.name)

describe('db/schema 인덱스 정의 (P-02)', () => {
    test('posts 는 공개 목록 조회용 복합 인덱스를 가진다', () => {
        expect(indexColumns(posts, 'idx_posts_published_hide_created')).toEqual(['isPublished', 'isHide', 'created_at'])
    })

    test('comments 는 게시글별 최신순 조회용 복합 인덱스를 가진다', () => {
        expect(indexColumns(comments, 'idx_comments_post_created')).toEqual(['postId', 'created_at'])
    })

    test('messages 는 사용자별 미삭제 최신순 조회용 복합 인덱스를 가진다', () => {
        expect(indexColumns(messages, 'idx_messages_user_deleted_created')).toEqual(['userId', 'deleted_at', 'created_at'])
    })

    test('log_events 는 created_at 단일 인덱스를 가진다', () => {
        expect(indexColumns(logEvents, 'idx_log_events_created')).toEqual(['created_at'])
    })

    test('weather_api_log 는 created_at 단일 인덱스를 가진다', () => {
        expect(indexColumns(weatherApiLog, 'idx_weather_api_log_created')).toEqual(['created_at'])
    })

    test('image_assets 는 created_at 단일 인덱스를 가진다', () => {
        expect(indexColumns(imageAssets, 'idx_image_assets_created')).toEqual(['created_at'])
    })

    test('mail_messages 는 Gmail 계정 단위 조회·삭제용 (account_id, remote_message_id) 인덱스를 가진다', () => {
        expect(indexColumns(mailMessages, 'idx_mail_messages_account_remote')).toEqual(['account_id', 'remote_message_id'])
    })

    test('mail_sync_logs 는 계정별 최신순 조회용 복합 인덱스를 가진다', () => {
        expect(indexColumns(mailSyncLogs, 'idx_mail_sync_logs_account_created')).toEqual(['account_id', 'created_at'])
    })

    test('resumes 는 타입별 최신순 조회용 복합 인덱스를 가진다', () => {
        expect(indexColumns(resumes, 'idx_resumes_type_updated')).toEqual(['type', 'updated_at'])
    })

    test('추가한 인덱스명은 idx_<table>_<cols> 규칙을 따른다', () => {
        expect(indexNames(posts)).toContain('idx_posts_published_hide_created')
        expect(indexNames(comments)).toContain('idx_comments_post_created')
        expect(indexNames(messages)).toContain('idx_messages_user_deleted_created')
        expect(indexNames(imageAssets)).toContain('idx_image_assets_created')
    })
})

describe('db/schema 중복 인덱스 제거 (P-02)', () => {
    test('calendar_event.uid 는 unique 만 남고 별도 index 는 없다', () => {
        expect(calendarEvent.uid.isUnique).toBe(true)
        expect(indexNames(calendarEvent)).not.toContain('idx_calendar_event_uid')
        expect(indexColumns(calendarEvent, 'idx_calendar_event_uid')).toBeNull()
    })

    test('calendar_subscription.token / ics_token 은 unique 만 남고 별도 index 는 없다', () => {
        expect(calendarSubscription.token.isUnique).toBe(true)
        expect(calendarSubscription.icsToken.isUnique).toBe(true)
        expect(indexNames(calendarSubscription)).not.toContain('idx_subscription_token')
        expect(indexNames(calendarSubscription)).not.toContain('idx_subscription_ics_token')
    })

    test('calendar_event 의 나머지 인덱스는 유지된다', () => {
        expect(indexNames(calendarEvent).toSorted()).toEqual([
            'idx_calendar_event_group',
            'idx_calendar_event_user',
            'idx_calendar_event_user_dtstart',
        ])
    })

    test('calendar_subscription.user_id 는 FK 라 단일 index 를 unique 와 함께 유지한다(drizzle push 가 생성보다 삭제를 먼저 실행)', () => {
        expect(uniqueConstraintNames(calendarSubscription)).toContain('uq_calendar_subscription_user')
        expect(indexColumns(calendarSubscription, 'idx_subscription_user')).toEqual(['user_id'])
    })

    test('mail_sync_logs.account_id 는 FK 라 단일 index 를 복합 인덱스와 함께 유지한다', () => {
        expect(indexColumns(mailSyncLogs, 'idx_mail_sync_logs_account')).toEqual(['account_id'])
        expect(indexColumns(mailSyncLogs, 'idx_mail_sync_logs_account_created')).toEqual(['account_id', 'created_at'])
    })
})

describe('db/schema 기존 인덱스 유지', () => {
    test('log_events 는 기존 복합 인덱스 4종에 created 인덱스만 더해진다', () => {
        expect(indexNames(logEvents).toSorted()).toEqual([
            'idx_log_events_code_resolved',
            'idx_log_events_created',
            'idx_log_events_device_created',
            'idx_log_events_service_created',
            'idx_log_events_severity_created',
        ])
    })

    test('weather_api_log 의 기존 인덱스 2종이 그대로 있다', () => {
        expect(indexColumns(weatherApiLog, 'idx_weather_api_log_user')).toEqual(['user_id'])
        expect(indexColumns(weatherApiLog, 'idx_weather_api_log_key_created')).toEqual(['key_id', 'created_at'])
    })

    test('resumes 의 기존 사용자 인덱스가 그대로 있다', () => {
        expect(indexColumns(resumes, 'idx_resumes_user')).toEqual(['user_id'])
    })
})

describe('db/schema posts 예약 발행 · 임시저장 컬럼', () => {
    test('published_at 은 NULL 을 허용하는 datetime 이고 기본값이 없다', () => {
        const column = columnOf(posts, 'published_at')

        expect(column?.getSQLType()).toBe('datetime')
        expect(column?.notNull).toBe(false)
        expect(column?.hasDefault).toBe(false)
    })

    test('revision 은 기본값 0 인 NOT NULL 정수다', () => {
        const column = columnOf(posts, 'revision')

        expect(column?.getSQLType()).toBe('int')
        expect(column?.notNull).toBe(true)
        expect(column?.default).toBe(0)
    })

    test('categoryId 는 초안을 위해 NULL 을 허용하고 categories FK 는 그대로다', () => {
        expect(columnOf(posts, 'categoryId')?.notNull).toBe(false)
        expect(foreignKeysOf(posts)).toEqual([
            { columns: ['categoryId'], foreignTable: 'categories', foreignColumns: ['categoryId'], onDelete: undefined },
        ])
    })

    test('description 은 longtext NOT NULL 이다', () => {
        const column = columnOf(posts, 'description')

        expect(column?.getSQLType()).toBe('longtext')
        expect(column?.notNull).toBe(true)
    })

    test('공개 조회용 idx_posts_public_published(isPublished, isHide, published_at) 를 더하고 옛 인덱스는 유지한다', () => {
        expect(indexColumns(posts, 'idx_posts_public_published')).toEqual(['isPublished', 'isHide', 'published_at'])
        expect(indexNames(posts).toSorted()).toEqual(['idx_posts_public_published', 'idx_posts_published_hide_created'])
    })
})

describe('db/schema post_drafts', () => {
    test('물리 테이블명은 post_drafts 이고 post_id 가 PK 다(글당 1행)', () => {
        expect(getTableConfig(postDrafts).name).toBe('post_drafts')
        expect(columnOf(postDrafts, 'post_id')?.primary).toBe(true)
    })

    test('post_id 는 posts 를 cascade 로, category_id 는 categories 를 set null 로 참조한다', () => {
        expect(foreignKeysOf(postDrafts)).toEqual([
            { columns: ['post_id'], foreignTable: 'posts', foreignColumns: ['postId'], onDelete: 'cascade' },
            { columns: ['category_id'], foreignTable: 'categories', foreignColumns: ['categoryId'], onDelete: 'set null' },
        ])
    })

    test('tag_ids 는 기본값 없는 NULL 허용 json 이다', () => {
        const column = columnOf(postDrafts, 'tag_ids')

        expect(column?.getSQLType()).toBe('json')
        expect(column?.notNull).toBe(false)
        expect(column?.hasDefault).toBe(false)
    })

    test('컬럼은 snake_case 이고 description 은 longtext, revision 기본값은 1 이다', () => {
        expect(getTableConfig(postDrafts).columns.map((column) => column.name)).toEqual([
            'post_id',
            'title',
            'description',
            'category_id',
            'tag_ids',
            'is_notice',
            'is_hide',
            'is_comment',
            'revision',
            'base_revision',
            'saved_at',
            'created_at',
        ])
        expect(columnOf(postDrafts, 'description')?.getSQLType()).toBe('longtext')
        expect(columnOf(postDrafts, 'revision')?.default).toBe(1)
        expect(columnOf(postDrafts, 'base_revision')?.notNull).toBe(true)
    })
})

describe('db/schema site_tools', () => {
    test('slug 에 이름 있는 unique uq_site_tools_slug 를 둔다', () => {
        expect(uniqueConstraintColumns(siteTools, 'uq_site_tools_slug')).toEqual(['slug'])
    })

    test('공개 목록용 idx_site_tools_hide_sort(is_hide, sort_order) 를 둔다', () => {
        expect(indexColumns(siteTools, 'idx_site_tools_hide_sort')).toEqual(['is_hide', 'sort_order'])
    })

    test('sort_order 기본값 0, is_hide 기본값 false 이고 FK 는 없다', () => {
        expect(columnOf(siteTools, 'sort_order')?.default).toBe(0)
        expect(columnOf(siteTools, 'is_hide')?.default).toBe(false)
        expect(foreignKeysOf(siteTools)).toEqual([])
    })

    test('길이 제한: slug 50 · label 100 · href 500 · icon 50', () => {
        expect(columnOf(siteTools, 'slug')?.getSQLType()).toBe('varchar(50)')
        expect(columnOf(siteTools, 'label')?.getSQLType()).toBe('varchar(100)')
        expect(columnOf(siteTools, 'href')?.getSQLType()).toBe('varchar(500)')
        expect(columnOf(siteTools, 'icon')?.getSQLType()).toBe('varchar(50)')
    })
})
