import { describe, expect, test } from 'bun:test'
import type { Actor } from '../session'
import { CONSOLE_ORIGIN } from './request'
import { useHub, type Hub } from './server'

const [ADMIN, NORMAL, OTHER] = ['compare-user-admin', 'compare-user-normal', 'compare-user-other'] as const
const HOUR_MS = 60 * 60 * 1000
const DAY_MS = 24 * HOUR_MS
const SETTLE_MS = 3000

const countRows = async ({ sql }: Hub, rows: string) => {
    const [row]: { total: number | string }[] = await sql.unsafe(`SELECT COUNT(*) AS total FROM ${rows}`)
    return Number(row?.total)
}

describe('내 현황', () => {
    type Overview = {
        services: Record<string, { isConfigured: boolean }>
        ai: Record<string, unknown>[]
        mail: Record<string, unknown>[]
        drive: { used: number; total: number }
        counts: Record<string, number>
        expiring: { kind: string; id: number; name: string | null; expiresAt: string }[]
    }
    const createReader = (getHub: () => Hub) => async (actor: Actor) => {
        const { status, json, text } = await getHub().request('/api/me/overview', { actor })
        if (status !== 200) throw new Error(`${status} ${text}`)
        return (json as { data: Overview }).data
    }

    describe('모두 구성된 hub', () => {
        const getHub = useHub()
        const read = createReader(getHub)

        test('아무것도 없는 사용자도 200 이다', async () => {
            expect(await read('editor')).toEqual({
                services: { ai: { isConfigured: true }, spotify: { isConfigured: true }, googleMail: { isConfigured: true } },
                ai: [],
                mail: [],
                drive: { used: 0, total: 10485760 },
                counts: {
                    apiTokens: 0,
                    weatherKeys: 0,
                    spotifyKeys: 0,
                    widgetTokens: 0,
                    spotifyAccounts: 0,
                    events: 0,
                    calendarGroups: 0,
                    folders: 0,
                    assets: 0,
                    resumes: 0,
                },
                expiring: [],
            })
        })

        test('연결의 상태를 그대로 알린다. 다시 인증할 것을 숨기지 않는다', async () => {
            const { ai, mail } = await read('admin')
            expect(ai.toSorted((left, right) => Number(left.id) - Number(right.id))).toEqual([
                { id: 4, provider: 'codex', status: 'active', statusDetail: null },
                { id: 5, provider: 'anthropic', status: 'reauth_required', statusDetail: '다시 등록 필요' },
                { id: 6, provider: 'ollama', status: 'disabled', statusDetail: null },
            ])
            expect(mail).toEqual([{ id: 7, email: 'admin@naver.test', isActive: true, lastSyncAt: null, lastSyncStatus: null }])
        })

        test('본인의 것만 센다', async () => {
            for (const [actor, id] of [
                ['user', NORMAL],
                ['admin', ADMIN],
                ['other', OTHER],
            ] as const) {
                const { counts, drive, mail } = await read(actor)
                const count = async (table: string) => countRows(getHub(), `${table} WHERE user_id = '${id}'`)
                expect([actor, counts]).toEqual([
                    actor,
                    {
                        apiTokens: await count('api_token'),
                        weatherKeys: await count('weather_api_key'),
                        spotifyKeys: await count('spotify_api_keys'),
                        widgetTokens: await count('spotify_widget_tokens'),
                        spotifyAccounts: await count('spotify_accounts'),
                        events: await count('calendar_event'),
                        calendarGroups: await count('calendar_group'),
                        folders: await count('drive_folders'),
                        assets: await count('cloud_assets'),
                        resumes: await count('resumes'),
                    },
                ])
                expect(mail).toHaveLength(await count('mail_accounts'))
                const quota = (await getHub().request('/api/drive/quota', { actor })).json as { data: { used: number; total: number } }
                expect(drive).toEqual({ used: quota.data.used, total: quota.data.total })
            }
            expect((await read('user')).counts).toMatchObject({ events: 4, folders: 4, assets: 7, resumes: 3 })
        })

        test('14일 안에 끝나는 키만 끝나는 순서로 알린다', async () => {
            const { sql } = getHub()
            const at = (days: number) => new Date(Date.now() + days * DAY_MS)
            await sql`
                INSERT INTO api_token (id, user_id, token, name, expires_at) VALUES
                    (801, ${NORMAL}, 'a', '곧', ${at(13.99)}), (802, ${NORMAL}, 'b', '아직', ${at(14.01)}),
                    (803, ${NORMAL}, 'c', '지남', ${at(-0.01)}), (804, ${ADMIN}, 'd', '남의 것', ${at(1)})`
            await sql`UPDATE weather_api_key SET expires_at = ${at(3)} WHERE id = 2`
            await sql`UPDATE spotify_api_keys SET expires_at = ${at(7)} WHERE id = 1`
            const { expiring } = await read('user')
            expect(expiring.map(({ kind, id, name }) => [kind, id, name])).toEqual([
                ['weatherKey', 2, null],
                ['spotifyKey', 1, '스크립트'],
                ['apiToken', 801, '곧'],
            ])
            expect(Math.abs(Date.parse(expiring[0]?.expiresAt ?? '') - at(3).getTime())).toBeLessThan(HOUR_MS)
        })
    })

    describe('아무것도 구성되지 않은 hub', () => {
        const getHub = useHub({ environment: { AI_ENCRYPTION_KEY: '', SPOTIFY_CLIENT_ID: '', GOOGLE_CLIENT_ID: '' } })

        test('구성되지 않았다고 알리고, 있던 연결은 보인다', async () => {
            const { services, ai } = await createReader(getHub)('user')
            expect(services).toEqual({ ai: { isConfigured: false }, spotify: { isConfigured: false }, googleMail: { isConfigured: false } })
            expect(ai).toHaveLength(3)
        })
    })
})

describe('관리 현황', () => {
    const getHub = useHub()
    type Dashboard = {
        counts: Record<string, number>
        todo: { kind: string; count: number }[]
        sessions?: { active: number }
        drive?: { assets: number; bytes: number }
        weather?: { requests24h: number; failed24h: number }
        logs?: { events24h: number; errors24h: number; unresolved: number }
        requestsByHour?: { hour: string; count: number; errorCount: number }[]
    }
    const read = async (actor: Actor = 'admin') => {
        const { status, json, text } = await getHub().request('/api/admin/dashboard', { actor, origin: CONSOLE_ORIGIN })
        if (status !== 200) throw new Error(`${status} ${text}`)
        return (json as { data: Dashboard }).data
    }
    const readTask = async (kind: string) => (await read()).todo.find((task) => task.kind === kind)?.count

    test('역할마다 볼 수 있는 것만 받는다', async () => {
        const describeSections = async (actor: Actor) => {
            const { counts, todo, ...sections } = await read(actor)
            return {
                counts: Object.keys(counts).toSorted(),
                todo: todo.map(({ kind }) => kind).toSorted(),
                sections: Object.keys(sections).toSorted(),
            }
        }
        expect(await describeSections('editor')).toEqual({ counts: ['comments', 'messages', 'posts'], todo: ['scheduledPosts'], sections: [] })
        expect(await describeSections('operator')).toEqual({
            counts: [],
            todo: ['unresolvedErrors', 'weatherKeysNearLimit'],
            sections: ['logs', 'requestsByHour', 'weather'],
        })
        expect(await describeSections('admin')).toEqual({
            counts: ['apiTokens', 'comments', 'events', 'mailAccounts', 'messages', 'posts', 'resumes', 'spotifyAccounts', 'users'],
            todo: ['aiReauth', 'failedMailSyncs', 'scheduledPosts', 'unresolvedErrors', 'weatherKeysNearLimit'],
            sections: ['drive', 'logs', 'requestsByHour', 'sessions', 'weather'],
        })
    })

    test('수가 표와 같고, 끝난 세션은 세지 않는다', async () => {
        const { counts, sessions, drive, logs, weather } = await read()
        const count = async (rows: string) => countRows(getHub(), rows)
        expect(counts).toEqual({
            users: await count('user'),
            posts: await count('posts'),
            comments: await count('comments'),
            messages: await count('messages'),
            mailAccounts: await count('mail_accounts'),
            spotifyAccounts: await count('spotify_accounts'),
            events: await count('calendar_event'),
            resumes: await count('resumes'),
            apiTokens: await count('api_token'),
        })
        expect(sessions).toEqual({ active: 7 })
        expect(await count('session')).toBe(8)
        // The two uploads of 60 bytes that never finished are files as well, but take up no space.
        expect(drive).toEqual({ assets: 8, bytes: 6090 })
        expect(logs?.unresolved).toBe(await count('log_events WHERE resolved_at IS NULL'))
        expect(logs?.errors24h).toBe(await count('log_events WHERE severity >= 40 AND created_at >= NOW() - INTERVAL 1 DAY'))
        expect(weather).toEqual({ requests24h: 1, failed24h: 0 })
    })

    test('지난 24시간의 날씨 요청과 이벤트만 센다', async () => {
        const { sql } = getHub()
        const before = await read()
        const at = (hours: number) => new Date(Date.now() - hours * HOUR_MS)
        await sql`
            INSERT INTO weather_api_log (key_id, endpoint, status_code, created_at) VALUES
                (3, 'a', 500, ${at(23.9)}), (3, 'a', 400, ${at(1)}), (3, 'a', 200, ${at(1)}), (3, 'a', 500, ${at(24.1)})`
        await sql`
            INSERT INTO log_events (service, error_code, severity, created_at) VALUES
                ('a', 'A', 40, ${at(23.9)}), ('a', 'A', 39, ${at(1)}), ('a', 'A', 50, ${at(24.1)})`
        const after = await read()
        expect(after.weather).toEqual({ requests24h: 4, failed24h: 2 })
        expect(after.logs).toEqual({
            events24h: (before.logs?.events24h ?? 0) + 2,
            errors24h: (before.logs?.errors24h ?? 0) + 1,
            unresolved: (before.logs?.unresolved ?? 0) + 3,
        })
    })

    test('올리는 중인 파일은 하루까지만 용량에 넣는다', async () => {
        const measure = async (status: string, hoursAgo: number) => {
            await getHub().sql`
                UPDATE cloud_assets SET upload_status = ${status}, updated_at = ${new Date(Date.now() - hoursAgo * HOUR_MS)} WHERE id IN (4, 8)`
            return (await read()).drive
        }
        const [finished, uploads] = [6090, 60]
        for (const status of ['preparing', 'uploading']) {
            expect([status, await measure(status, 23.9)]).toEqual([status, { assets: 8, bytes: finished + uploads }])
            expect([status, await measure(status, 24.1)]).toEqual([status, { assets: 8, bytes: finished }])
        }
        expect(await measure('failed', 0)).toEqual({ assets: 8, bytes: finished })
    })

    describe('먼저 처리할 것', () => {
        test('해결하지 않은 오류만 세고, 경고는 세지 않는다', async () => {
            const { sql } = getHub()
            await sql`UPDATE log_events SET resolved_at = NOW()`
            expect(await readTask('unresolvedErrors')).toBe(0)
            await sql`INSERT INTO log_events (service, error_code, severity) VALUES ('a', 'A', 39), ('a', 'A', 40), ('a', 'A', 50)`
            expect(await readTask('unresolvedErrors')).toBe(2)
        })

        test('실패한 메일 동기화는 켜 둔 계정만 센다', async () => {
            expect(await readTask('failedMailSyncs')).toBe(1)
            await getHub().sql`UPDATE mail_accounts SET last_sync_status = 'error' WHERE id IN (1, 2)`
            await getHub().sql`UPDATE mail_accounts SET is_active = 0 WHERE id = 2`
            expect(await readTask('failedMailSyncs')).toBe(2)
        })

        test('다시 인증할 AI 연결과 예약 글', async () => {
            expect(await readTask('aiReauth')).toBe(1)
            expect(await readTask('scheduledPosts')).toBe(1)
            await getHub().sql`UPDATE posts SET published_at = '2036-01-01', isPublished = 0 WHERE postId = 4`
            expect(await readTask('scheduledPosts')).toBe(1)
        })

        test('예약 글의 수는 블로그의 예약 목록과 같다', async () => {
            const { sql, request } = getHub()
            const compare = async () => {
                const listed = (await request('/api/blog/posts?status=scheduled', { actor: 'editor', origin: CONSOLE_ORIGIN })).json
                const counted = (await request('/api/blog/admin/posts/counts', { actor: 'editor', origin: CONSOLE_ORIGIN })).json
                const { total } = (listed as { pagination: { total: number } }).pagination
                return [await readTask('scheduledPosts'), total, (counted as { data: { scheduled: number } }).data.scheduled]
            }
            await sql`UPDATE posts SET isPublished = 0`
            expect(await compare()).toEqual([0, 0, 0])
            await sql`UPDATE posts SET isPublished = 1, isHide = 0, published_at = '2036-01-01' WHERE postId = 1`
            expect(await compare()).toEqual([1, 1, 1])
            await sql`UPDATE posts SET isPublished = 1, isHide = 0, published_at = NULL WHERE postId = 2`
            expect(await compare()).toEqual([2, 2, 2])
            await sql`UPDATE posts SET isHide = 1 WHERE postId IN (1, 2)`
            expect(await compare()).toEqual([0, 0, 0])
        })

        test('하루 한도의 80% 를 쓴 날씨 키만 센다', async () => {
            const { sql } = getHub()
            await sql`DELETE FROM weather_api_log`
            await sql`UPDATE weather_api_key SET daily_limit = 10, expires_at = NULL`
            const use = async (keyId: number, times: number, hoursAgo: number) => {
                for (let index = 0; index < times; index += 1)
                    await sql`
                        INSERT INTO weather_api_log (key_id, endpoint, status_code, created_at)
                        VALUES (${keyId}, 'a', 200, ${new Date(Date.now() - hoursAgo * HOUR_MS)})`
            }
            await use(1, 7, 1)
            await use(1, 5, 25)
            expect(await readTask('weatherKeysNearLimit')).toBe(0)
            await use(1, 1, 1)
            expect(await readTask('weatherKeysNearLimit')).toBe(1)
            await sql`UPDATE weather_api_key SET expires_at = '2026-01-01' WHERE id = 1`
            expect(await readTask('weatherKeysNearLimit')).toBe(0)
        })
    })

    test('시간별 요청은 지금 시간까지 24칸이고, 경계에 있는 기록을 두 번 세지 않는다', async () => {
        const { sql, waitFor } = getHub()
        // Requests of the other tests are still on their way.
        await getHub().request('/api/nowhere/before-hours')
        await waitFor(async () => (await countRows(getHub(), "api_request_log WHERE path = '/api/nowhere/before-hours'")) || undefined)
        // Shortly before a full hour, the hub would answer in the next one.
        const remaining = HOUR_MS - (Date.now() % HOUR_MS)
        if (remaining < SETTLE_MS) await Bun.sleep(remaining)
        const hour = Math.floor(Date.now() / HOUR_MS) * HOUR_MS
        await sql`DELETE FROM api_request_log`
        for (const [offset, status] of [
            [-23 * HOUR_MS - 1, 200],
            [-23 * HOUR_MS, 200],
            [-2 * HOUR_MS - 1, 399],
            [-2 * HOUR_MS, 404],
            [-HOUR_MS - 1, 500],
        ] as const)
            await sql`INSERT INTO api_request_log (method, path, status_code, created_at) VALUES ('GET', '/', ${status}, ${new Date(hour + offset)})`
        const { requestsByHour = [] } = await read('operator')
        const key = (offset: number) => new Date(hour + offset * HOUR_MS).toISOString()
        expect(requestsByHour.filter((entry) => entry.hour !== key(0))).toEqual([
            { hour: key(-23), count: 1, errorCount: 0 },
            { hour: key(-3), count: 1, errorCount: 0 },
            { hour: key(-2), count: 2, errorCount: 2 },
        ])
    })
})
