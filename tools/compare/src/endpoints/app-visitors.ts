import type { SQL } from 'bun'
import { readFileSync } from 'node:fs'
import { resolve } from 'node:path'
import ticket from '../../../../contract/rbms/match/ticket.json'
import basicChart from '../../../../src/rbms/synthesis/contract/basic-160.spec.json'
import { SECRET as LAZY_SECRET, createToken } from '../apps/lazy/visitors'
import { REPOSITORY_DIR } from '../config'
import { createSessionCookie } from '../session'
import type { AppVisitors } from './types'

type Member = Parameters<AppVisitors['createHeaders']>[0]

/** Whose the sessions of these tests are. The first one owns what others must not get at. */
const USERS: Record<Member, string> = {
    admin: 'compare-user-admin',
    user: 'compare-user-normal',
    expired: 'compare-user-normal',
    editor: 'compare-user-editor',
    operator: 'compare-user-operator',
}
const MEMBERS = Object.keys(USERS) as Member[]
const PEOPLE = MEMBERS.filter((member) => member !== 'expired')

/** Runs statements one after another. All of them leave alone what is there already, because they run before every request. */
const runAll = async (sql: SQL, statements: string[]) => {
    for (const statement of statements) await sql.unsafe(statement)
}

/** What the applications need besides the settings of the hub. Every value is made up for these tests. */
export const APP_ENVIRONMENT = {
    LAZY_PUBLIC_URL: 'https://lazy.example.test',
    LAZY_JWT_SECRET: LAZY_SECRET,
    RBMS_PUBLIC_URL: 'https://rbms.example.test',
    RBMS_MATCH_SERVER_URL: 'wss://match.example.test',
    RBMS_MATCH_TICKET_PRIVATE_KEY: ticket.private_key,
    RBMS_AI_CREDENTIAL_KEKS: JSON.stringify({ v1: Buffer.alloc(32, 1).toString('base64') }),
    RBMS_AI_CREDENTIAL_KEK_CURRENT: 'v1',
    TRIP_APP_ENCRYPTION_KEY: Buffer.alloc(32, 7).toString('base64'),
    TRIP_R2_ACCOUNT_ID: 'compare',
    TRIP_R2_ACCESS_KEY_ID: 'compare-r2-id',
    TRIP_R2_SECRET_ACCESS_KEY: 'compare-r2-secret',
    TRIP_R2_BUCKET: 'compare-bucket',
    TRIP_R2_PUBLIC_BASE_URL: 'https://images.example.test',
}

const tokenOf = (site: string, member: Member) => `${site}-permission-${member}`

/** The sessions of a site with a domain of its own. They end with those of the hub, which were made a moment ago. */
const createSiteSessions = (site: string) =>
    MEMBERS.map(
        (member) => `
            REPLACE INTO site_session (token_hash, site, user_id, hub_session_id, expires_at)
            SELECT SHA2('${tokenOf(site, member)}', 256), '${site}', user_id, id, expires_at FROM session WHERE id = 'permission-${member}'`,
    )

/** Visitors with a cookie of the site. */
const createSiteVisitors = (site: string, origin: string, belongings: string[]): AppVisitors => ({
    origin,
    createHeaders: (member) => ({ cookie: `__Host-${site}.session=${tokenOf(site, member)}` }),
    restoreSessions: async (sql) => runAll(sql, [...createSiteSessions(site), ...belongings]),
})

const RBMS_ORIGIN = APP_ENVIRONMENT.RBMS_PUBLIC_URL
const rbmsAccountOf = (member: Member) => `rbms-${member}`
/** A chart of the table that comes with the server. */
const RATED_CHART = '0077fe17f69a9db8922c16ac00df960f'
/** The folder of the administrator with that chart in it. */
export const RBMS_FOLDER = { id: `uf_${'a'.repeat(30)}`, md5: RATED_CHART }
/** What the administrator wants to reach, and a chart that was made for them. */
export const RBMS_GOAL_ID = `aig_${'a'.repeat(30)}`
export const RBMS_TRAINING_ID = `tc_${'a'.repeat(32)}`
const TRAINING_REQUEST = { description: '관리자 지시', advice: '' }
const TRAINING_PROFILE = { profile_version: 1, fingerprint: 'f'.repeat(64), computed_at: 1, targets: {} }
const RBMS_BELONGINGS = [
    ...PEOPLE.map(
        (member) => `
            INSERT IGNORE INTO rbms_account (id, user_id, login_id, name, email, linked_at, created_at, updated_at)
            VALUES ('${rbmsAccountOf(member)}', '${USERS[member]}', '${member}', '${member}', '${member}@rbms.test', NOW(), NOW(), NOW())`,
    ),
    ...MEMBERS.map((member) => {
        const owner = rbmsAccountOf(member === 'expired' ? 'user' : member)
        const label = member === 'admin' ? '관리자 지시' : '게임'
        return `
            REPLACE INTO rbms_api_token (id, account_id, token_hash, label, last_used_at, created_at, revoked)
            VALUES ('rbms-token-${member}', '${owner}', SHA2('${tokenOf('rbms', member)}', 256), '${label}', UNIX_TIMESTAMP() * 1000, NOW(), ${member === 'expired'})`
    }),
    `INSERT IGNORE INTO rbms_setting_blob (account_id, name, format, content) VALUES ('rbms-admin', 'player', 'ron', '관리자 지시')`,
    `INSERT IGNORE INTO rbms_user_dan (account_id, \`system\`, label, \`rank\`, course_hash, course_score_id, course_gauge, gauge, acquired_at)
     VALUES ('rbms-admin', 'stella', 'st0', 0, 'course', 'run', 'LR2', 6, 1)`,
    `INSERT IGNORE INTO rbms_ai_credential (account_id, provider, ciphertext, iv, auth_tag, wrapped_dek, dek_iv, dek_tag, kek_version, key_hint)
     VALUES ('rbms-admin', 'openai', '', '', '', '', '', '', 'v1', '6789')`,
    "INSERT IGNORE INTO rbms_ai_user_setting (account_id, monthly_token_limit) VALUES ('rbms-admin', 1000)",
    `INSERT IGNORE INTO ai_usage (user_id, day, consumer, calls, input_tokens)
     SELECT user_id, DATE_FORMAT(UTC_DATE(), '%Y-%m-%d'), 'rbms', 3, 100 FROM rbms_account WHERE id = 'rbms-admin' AND user_id IS NOT NULL`,
    `INSERT IGNORE INTO rbms_chart (sha256, md5, title, notes) VALUES (REPEAT('ab', 32), '${RATED_CHART}', '곡', 900)`,
    `INSERT IGNORE INTO rbms_score (id, account_id, chart_sha256, chart_md5, clear, ex_score, notes, played_at, ranked)
     VALUES ('sc_admin', 'rbms-admin', REPEAT('ab', 32), '${RATED_CHART}', 5, 1500, 900, 1, TRUE)`,
    "INSERT IGNORE INTO rbms_chart_best (chart_sha256, account_id, score_id, clear, ex_score) VALUES (REPEAT('ab', 32), 'rbms-admin', 'sc_admin', 5, 1500)",
    // Only somebody who has played lately has something in the calendar.
    `INSERT IGNORE INTO rbms_score (id, account_id, chart_sha256, chart_md5, clear, ex_score, notes, played_at, ranked)
     VALUES ('sc_admin-now', 'rbms-admin', REPEAT('ab', 32), '${RATED_CHART}', 5, 1400, 900, UNIX_TIMESTAMP() * 1000, TRUE)`,
    `INSERT IGNORE INTO rbms_user_folder (id, account_id, name, description, item_count, updated_at)
     VALUES ('${RBMS_FOLDER.id}', 'rbms-admin', '관리자 지시', '', 1, 1)`,
    `INSERT IGNORE INTO rbms_user_folder_item (folder_id, md5, title) VALUES ('${RBMS_FOLDER.id}', '${RBMS_FOLDER.md5}', '곡')`,
    "INSERT IGNORE INTO rbms_course (course_hash, name) VALUES ('course', '관리자 지시')",
    `INSERT IGNORE INTO rbms_course_score (id, account_id, course_hash, clear, ex_score, max_ex_score, played_at)
     VALUES ('cs_admin', 'rbms-admin', 'course', 5, 1500, 2000, 1)`,
    `INSERT IGNORE INTO rbms_ai_goal (id, account_id, kind, params, created_at)
     VALUES ('${RBMS_GOAL_ID}', 'rbms-admin', 'clear_all_level', '{"table":"insane1","level":"24"}', 1)`,
    `INSERT IGNORE INTO rbms_training_chart (id, account_id, md5, sha256, title, play_level, bpm, note_count, length_ms, generator_version, spec, request, profile_snapshot, bms, provider, model, created_at)
     VALUES ('${RBMS_TRAINING_ID}', 'rbms-admin', REPEAT('a', 32), REPEAT('a', 64), '관리자 지시', 12, 160, 300, 58000, 3, '${JSON.stringify(basicChart.spec)}', '${JSON.stringify(TRAINING_REQUEST)}', '${JSON.stringify(TRAINING_PROFILE)}', '', 'openai', 'made-up', 1)`,
    // A run that cannot be taken apart, which the profile of the player counts.
    `INSERT IGNORE INTO rbms_play_trace (id, score_id, account_id, chart_sha256, played_at, format_version, data, created_at)
     VALUES ('tr_admin', 'sc_admin-now', 'rbms-admin', REPEAT('ab', 32), UNIX_TIMESTAMP() * 1000, 1, '', 1)`,
    "INSERT IGNORE INTO rbms_play_share_setting (account_id, rival_segments, updated_at) VALUES ('rbms-admin', TRUE, 1)",
    "INSERT IGNORE INTO rbms_rival (account_id, rival_account_id) VALUES ('rbms-admin', 'rbms-editor')",
    "INSERT IGNORE INTO rbms_replay (id, account_id, chart_sha256, score_id, event_count, data) VALUES ('rp_admin', 'rbms-admin', REPEAT('ab', 32), 'sc_admin', 1, '')",
]

/** Those who use the pages of the rhythm game. */
export const RBMS_PAGE_VISITORS = createSiteVisitors('rbms', RBMS_ORIGIN, RBMS_BELONGINGS)

/** Those who play it. The game sends a token, which no browser sends on its own. */
export const RBMS_GAME_VISITORS: AppVisitors = {
    ...RBMS_PAGE_VISITORS,
    createHeaders: (member) => ({ authorization: `Bearer ${tokenOf('rbms', member)}` }),
}

/** Scripts, which send a token of the hub. */
export const RBMS_SCRIPT_VISITORS: AppVisitors = {
    origin: RBMS_ORIGIN,
    createHeaders: (member) => ({ authorization: `Bearer ${tokenOf('hub', member)}` }),
    restoreSessions: async (sql) =>
        runAll(
            sql,
            PEOPLE.flatMap((member) => [
                `DELETE FROM api_token WHERE token = SHA2('${tokenOf('hub', member)}', 256)`,
                `INSERT INTO api_token (user_id, token) VALUES ('${USERS[member]}', SHA2('${tokenOf('hub', member)}', 256))`,
            ]),
        ),
}

/** What belongs to the administrator in the score site. */
export const IIDX_IDS = { post: '1c000000-0000-4000-8000-000000000001', comment: '1d000000-0000-4000-8000-000000000001' }
const iidxAccountOf = (member: Member) => `1a000000-0000-4000-8000-00000000000${MEMBERS.indexOf(member) + 1}`
const PLAIN_TEXT = '{"type":"doc","content":[{"type":"paragraph","content":[{"type":"text","text":"내용"}]}]}'

export const IIDX_VISITORS = createSiteVisitors('iidx', 'https://iidx.hyns.dev', [
    ...PEOPLE.flatMap((member) => [
        `INSERT IGNORE INTO iidx_account (id, user_id, email, name, linked_at, created_at, updated_at)
         VALUES ('${iidxAccountOf(member)}', '${USERS[member]}', '${member}@iidx.test', '${member}', NOW(), NOW(), NOW())`,
        `INSERT IGNORE INTO iidx_profile (account_id, handle, is_public, created_at, updated_at)
         VALUES ('${iidxAccountOf(member)}', 'p-${member}', TRUE, NOW(), NOW())`,
    ]),
    `INSERT IGNORE INTO iidx_post (id, author_id, kind, title, content, comment_count, created_at, updated_at)
     VALUES ('${IIDX_IDS.post}', '${iidxAccountOf('admin')}', 'general', '글', '${PLAIN_TEXT}', 1, NOW(), NOW())`,
    `INSERT IGNORE INTO iidx_comment (id, post_id, author_id, content, created_at)
     VALUES ('${IIDX_IDS.comment}', '${IIDX_IDS.post}', '${iidxAccountOf('admin')}', '댓글', NOW())`,
])

/** What belongs to the administrator in the trips. */
export const TRIP_IDS = {
    trip: '2c000000-0000-4000-8000-000000000001',
    day: '2c000000-0000-4000-8000-000000000002',
    kind: '2c000000-0000-4000-8000-000000000003',
    item: '2c000000-0000-4000-8000-000000000004',
    booking: '2c000000-0000-4000-8000-000000000005',
    invite: '2c000000-0000-4000-8000-000000000006',
    post: '2c000000-0000-4000-8000-000000000007',
    comment: '2c000000-0000-4000-8000-000000000008',
    answer: '2c000000-0000-4000-8000-00000000000e',
    conversation: '2c000000-0000-4000-8000-000000000009',
    message: '2c000000-0000-4000-8000-00000000000a',
    job: '2c000000-0000-4000-8000-00000000000b',
    proposal: '2c000000-0000-4000-8000-00000000000c',
    token: '2c000000-0000-4000-8000-00000000000d',
    member: USERS.editor,
}
const QUESTION_BOARD = '927f0e2b-cc33-4e77-b5c2-a2e5b1420e0f'
const { admin: OWNER } = USERS
const WELCOME_SOURCE = readFileSync(resolve(REPOSITORY_DIR, 'src/trip/welcome.rs'), 'utf8')
/** The versions of the documents that somebody has to have agreed to before writing anything. */
const DOCUMENTS = [...WELCOME_SOURCE.matchAll(/^pub const (TERMS|PRIVACY)_VERSION: &str = "([^"]+)";$/gm)].map(([, name = '', version = '']) => ({
    name: name.toLowerCase(),
    version,
}))
const TRIP_BELONGINGS = [
    ...PEOPLE.map(
        (member) => `
            INSERT IGNORE INTO trip_profile (user_id, name, username, display_username, created_at, updated_at)
            VALUES ('${USERS[member]}', '${member}', 't${member}', 't${member}', NOW(), NOW())`,
    ),
    ...PEOPLE.flatMap((member) =>
        DOCUMENTS.map(
            ({ name, version }) => `
                INSERT INTO trip_user_consent (id, user_id, document, version)
                SELECT UUID(), '${USERS[member]}', '${name}', '${version}' FROM DUAL
                WHERE NOT EXISTS (SELECT 1 FROM trip_user_consent WHERE user_id = '${USERS[member]}' AND document = '${name}' AND version = '${version}')`,
        ),
    ),
    `INSERT IGNORE INTO trip_trip (id, owner_id, title, destination, start_date, end_date)
     VALUES ('${TRIP_IDS.trip}', '${OWNER}', '관리자 일정', '도쿄', '2026-05-01', '2026-05-01')`,
    `INSERT IGNORE INTO trip_member (trip_id, user_id, role) VALUES ('${TRIP_IDS.trip}', '${OWNER}', 'owner'), ('${TRIP_IDS.trip}', '${TRIP_IDS.member}', 'viewer')`,
    `INSERT IGNORE INTO trip_schedule_kind (id, trip_id, \`key\`, label, legend_label, color_token)
     VALUES ('${TRIP_IDS.kind}', '${TRIP_IDS.trip}', 'planned', '계획', '계획 일정', 'muted')`,
    `INSERT IGNORE INTO trip_day (id, trip_id, day_index, date, short_label, title) VALUES ('${TRIP_IDS.day}', '${TRIP_IDS.trip}', 0, '2026-05-01', '1일', '첫날')`,
    `INSERT IGNORE INTO trip_schedule_item (id, day_id, time_label, title, kind_id) VALUES ('${TRIP_IDS.item}', '${TRIP_IDS.day}', '09:00', '아침', '${TRIP_IDS.kind}')`,
    `INSERT IGNORE INTO trip_booking (id, trip_id, title) VALUES ('${TRIP_IDS.booking}', '${TRIP_IDS.trip}', '숙소')`,
    `INSERT IGNORE INTO trip_invite (id, trip_id, email, role, invited_by) VALUES ('${TRIP_IDS.invite}', '${TRIP_IDS.trip}', 'secret@example.test', 'viewer', '${OWNER}')`,
    `INSERT IGNORE INTO trip_post (id, board_id, author_id, title, body, excerpt, comment_count)
     VALUES ('${TRIP_IDS.post}', '${QUESTION_BOARD}', '${OWNER}', '글', '${PLAIN_TEXT}', '내용', 1)`,
    `INSERT IGNORE INTO trip_comment (id, post_id, author_id, body) VALUES ('${TRIP_IDS.comment}', '${TRIP_IDS.post}', '${OWNER}', '댓글'), ('${TRIP_IDS.answer}', '${TRIP_IDS.post}', '${TRIP_IDS.member}', '답')`,
    `INSERT IGNORE INTO trip_ai_conversation (id, user_id, trip_id, title, provider, model)
     VALUES ('${TRIP_IDS.conversation}', '${OWNER}', '${TRIP_IDS.trip}', '관리자 지시', 'openai', 'gpt-5')`,
    `INSERT IGNORE INTO trip_ai_message (id, conversation_id, role, content) VALUES ('${TRIP_IDS.message}', '${TRIP_IDS.conversation}', 'user', '질문')`,
    `INSERT IGNORE INTO trip_ai_job (id, conversation_id, user_message_id, kind, status, attempts, error)
     VALUES ('${TRIP_IDS.job}', '${TRIP_IDS.conversation}', '${TRIP_IDS.message}', 'proposal', 'failed', 1, 'unknown')`,
    `INSERT IGNORE INTO trip_ai_proposal (id, job_id, trip_id, changes, base_trip_revision)
     VALUES ('${TRIP_IDS.proposal}', '${TRIP_IDS.job}', '${TRIP_IDS.trip}', '[]', 0)`,
    `INSERT IGNORE INTO trip_developer_api_token (id, user_id, token_hash, token_prefix, token_last4, label, scopes)
     VALUES ('${TRIP_IDS.token}', '${OWNER}', REPEAT('0', 64), 'trip_', '0000', '관리자 지시', '["trips:read"]')`,
]

/** The trips share the cookie of the hub. */
export const TRIP_VISITORS: AppVisitors = {
    origin: 'https://trip.gumyo.net',
    createHeaders: (member) => ({ cookie: createSessionCookie(member) }),
    restoreSessions: async (sql) => runAll(sql, TRIP_BELONGINGS),
}

/** The programs know people by their number at GitHub. */
const gitHubIdOf = (member: Member) => String(9000 + MEMBERS.indexOf(member))

/** The installed programs send a token that the server signed. */
export const LAZY_VISITORS: AppVisitors = {
    origin: APP_ENVIRONMENT.LAZY_PUBLIC_URL,
    createHeaders: (member) => ({
        authorization: `Bearer ${createToken({ sub: gitHubIdOf(member), login: member }, member === 'expired' ? { expiresAt: 1 } : {})}`,
    }),
    restoreSessions: async (sql) =>
        runAll(sql, [
            ...PEOPLE.map(
                (member) => `
                    INSERT IGNORE INTO account (id, account_id, provider_id, user_id, scope, created_at, updated_at)
                    VALUES ('permission-${member}', '${gitHubIdOf(member)}', 'github', '${USERS[member]}', '', NOW(), NOW())`,
            ),
            `INSERT IGNORE INTO lazy_environments (user_id, recipe_id, custom_path, enabled, updated_at)
             VALUES ('${OWNER}', 'go', '/관리자 지시', 1, NOW())`,
        ]),
}
