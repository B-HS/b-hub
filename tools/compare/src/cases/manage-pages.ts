import { PAGE_NORMALIZERS, openPage, submitForm } from '../page-requests'
import type { CompareCase, CompareSuite, Normalizer } from '../types'
import { AI_UPSTREAM } from './ai'
import { UPDATED_BY_CONTENT } from './resume'

const open = (path: string, extra: Partial<CompareCase> = {}, actor: 'user' | 'other' | 'admin' = 'user') =>
    openPage(`열기 ${path} ${actor}`, `/manage${path}`, actor, extra)
const submit = (path: string, fields: Record<string, string> = {}, extra: Partial<CompareCase> = {}, actor: 'user' | 'other' = 'user') =>
    submitForm(`보내기 ${path} ${JSON.stringify(fields).slice(0, 120)}`, `/manage${path}`, fields, actor, extra)
const showSecret = (path: string): CompareCase =>
    openPage(`비밀 값 보여 주기 ${path}`, `/manage${path}`, 'user', {
        request: { path: `/manage${path}`, actor: 'user', headers: { cookie: 'hub_reveal=secret%20value; manage_theme=dark' } },
    })

const NEW_IDS: Normalizer[] = [
    { pattern: /[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}/g, label: 'uuid' },
    { pattern: /(?<="ics_token":")[0-9a-f]{64}/g, label: 'token' },
    { pattern: /(?<="credentials":")v2:[^"]+/g, label: 'credentials' },
    { pattern: /(?<="(?:ctag|sync_token)":")m[0-9a-z]{7}/g, label: 'ctag' },
]
const INVALID_DATA = { status: 303, reason: '잘못된 JSON 을 무시하지 않고 알린다' }
const NUMERIC_ID = { status: 400, reason: '숫자가 아닌 ID 는 400 으로 통일' }
const NOT_MINE = { status: 303, reason: '본인 것이 아닌 키와 위젯은 바꾸지 못했다고 알린다' }
const COUNTS_FIRST = { count: 3, reason: '한 사람의 요청을 차례로 처리하고 개수를 셈' }
const STORES_MODELS = ['ai_models', 'ai_providers']
const EVENT = { summary: '새 일정', dtstart: '2026-09-01T10:00', dtend: '2026-09-01T11:30' }
const CV = JSON.stringify({ name: '이름' })

const ACCOUNT = [
    open(''),
    open('', {}, 'other'),
    open('/tokens'),
    open('/tokens?flash=ok'),
    submit('/tokens', { name: ' 새 토큰 ' }),
    submit('/tokens', { name: '' }),
    showSecret('/tokens'),
    submit('/tokens/2/delete'),
    submit('/tokens/1/delete'),
    submit('/tokens/abc/delete', {}, { intended: NUMERIC_ID }),
    open('/weather/keys'),
    submit('/weather/keys', { name: '새 키' }, { extraStatements: COUNTS_FIRST }),
    showSecret('/weather/keys'),
    submit('/weather/keys/2/delete'),
    submit('/weather/keys/1/delete', {}, { intended: NOT_MINE }),
]
const AI = [
    open('/ai/providers'),
    open('/ai/providers', {}, 'other'),
    open('/ai/providers?flash=err&code=ai_credentials_invalid'),
    submit('/ai/providers', { provider: 'anthropic', apiKey: '' }),
    submit('/ai/providers', { provider: 'nothing', apiKey: 'a' }),
    submit('/ai/providers', { provider: 'codex', accessToken: '', idToken: '', refreshToken: '' }),
    submit(
        '/ai/providers',
        { provider: 'ollama', apiKey: 'good-key', displayName: ' 새 연결 ' },
        { ignoredTables: STORES_MODELS, extraStatements: { count: 4, reason: '연결하면서 받은 모델을 함께 저장함' } },
    ),
    submit('/ai/providers', { provider: 'ollama', apiKey: 'bad-key' }),
    submit('/ai/providers/2/delete', {}, { ignoredTables: STORES_MODELS }),
    submit('/ai/providers/4/delete'),
    submit('/ai/providers/999/delete'),
]
const SPOTIFY = [
    open('/spotify/accounts'),
    open('/spotify/accounts', {}, 'other'),
    submit('/spotify/accounts/1/update', { displayName: ' 새 이름 ' }),
    submit('/spotify/accounts/3/update', { displayName: '', isActive: 'true' }),
    submit('/spotify/accounts/5/update', { displayName: '남의 계정' }),
    open('/spotify/keys'),
    submit('/spotify/keys', { spotifyAccountId: '1', name: '새 키' }, { extraStatements: COUNTS_FIRST }),
    submit('/spotify/keys', { spotifyAccountId: '5' }),
    submit('/spotify/keys', { spotifyAccountId: 'abc' }),
    showSecret('/spotify/keys'),
    submit('/spotify/keys/2/delete'),
    submit('/spotify/keys/3/delete', {}, { intended: NOT_MINE }),
    open('/spotify/widget-tokens'),
    submit('/spotify/widget-tokens', { spotifyAccountId: '2' }, { extraStatements: COUNTS_FIRST }),
    submit('/spotify/widget-tokens', {}),
    showSecret('/spotify/widget-tokens'),
    submit('/spotify/widget-tokens/3/toggle', { isActive: 'true', returnTo: '/manage/spotify/widget-tokens' }),
    submit('/spotify/widget-tokens/1/toggle', { isActive: 'false' }),
    submit('/spotify/widget-tokens/2/toggle', { isActive: 'false' }, { intended: NOT_MINE }),
    submit('/spotify/widget-tokens/4/delete'),
    submit(
        '/spotify/accounts/1/delete',
        {},
        { extraStatements: { count: 3, reason: '연결에 쓴 로그인 정보를 다른 계정이 쓰는지 확인하고 함께 지움' } },
    ),
    submit('/spotify/accounts/999/delete'),
]
const RESUMES = [
    open('/resume'),
    open('/resume?type=cv&size=5'),
    open('/resume?type=nothing'),
    submit('/resume', { type: 'cv', title: '새 이력', data: CV, isPublic: 'true' }),
    submit('/resume', { type: 'cv', title: '', data: CV }),
    submit('/resume', { type: 'cv', title: '새 이력', data: '{' }),
    submit('/resume', { type: 'cv', title: '새 이력', data: '' }),
    open('/resume/2'),
    open('/resume/2?flash=ok'),
    open('/resume/999'),
    open('/resume/abc', { intended: NUMERIC_ID }),
    submit('/resume/2/update', { title: '고친 제목', data: '' }, { normalize: [...PAGE_NORMALIZERS, UPDATED_BY_CONTENT] }),
    submit('/resume/2/update', { title: '', isPublic: 'true', data: '' }, { normalize: [...PAGE_NORMALIZERS, UPDATED_BY_CONTENT] }),
    submit('/resume/2/update', { title: '고친 제목', data: '{' }, { intended: INVALID_DATA }),
    submit('/resume/999/update', { title: '없는 이력서' }),
    submit('/resume/3/delete'),
    submit('/resume/999/delete'),
]
/** The new hub locks the calendar of the user first and reads what it changes again after that. */
const LOCKED: Partial<CompareCase> = { extraStatements: { count: 3, reason: '한 사용자의 달력 변경을 차례로 처리한다' } }
/** A new group comes after all others, and not at the same place as the first. */
const LAST: Partial<CompareCase> = { ...LOCKED, ignoredTables: ['calendar_group'] }
const CALENDAR = [
    open('/calendar/events'),
    open('/calendar/events', {}, 'other'),
    submit('/calendar/events', EVENT, LOCKED),
    submit('/calendar/events', { ...EVENT, isAllDay: 'true', location: ' 회의실 ', description: '설명\n둘째 줄' }, LOCKED),
    submit('/calendar/events', { ...EVENT, summary: ' ' }),
    submit('/calendar/events', { ...EVENT, dtstart: 'someday' }),
    open('/calendar/events/nothing'),
    open('/calendar/events/meeting-1%40b-calendar'),
    open('/calendar/events/meeting-1?flash=ok'),
    open('/calendar/events/weekly-3%40b-calendar'),
    submit('/calendar/events/meeting-1%40b-calendar/update', { ...EVENT, groupId: 'compare-group-home' }, LOCKED),
    submit('/calendar/events/weekly-3%40b-calendar/update', { ...EVENT, summary: '고친 반복', description: '설명' }, LOCKED),
    submit('/calendar/events/weekly-3%40b-calendar/update', { ...EVENT, dtend: '' }),
    submit('/calendar/events/nothing/update', EVENT, LOCKED),
    submit('/calendar/events/holiday-2/delete', {}, LOCKED),
    submit('/calendar/events/admin-5/delete', {}, LOCKED),
    open('/calendar/groups'),
    submit('/calendar/groups', { name: ' 새 그룹 ', color: '#ff0000' }, LAST),
    submit('/calendar/groups', { name: '새 그룹' }),
    submit('/calendar/groups/compare-group-work/update', { name: '일', color: '', isVisible: 'true' }, LOCKED),
    submit('/calendar/groups/compare-group-admin/update', { name: '남의 그룹' }, LOCKED),
    submit('/calendar/groups/compare-group-home/delete', {}, LOCKED),
    submit('/calendar/groups/compare-group-work/delete', {}, LOCKED),
    submit('/calendar/groups/nothing/update', { name: '이름' }, LOCKED),
    submit('/calendar/groups/nothing/delete', {}, LOCKED),
    open('/calendar/subscription'),
    open('/calendar/subscription', {}, 'other'),
    submit('/calendar/subscription', { name: ' 내 일정 ' }, {}, 'other'),
    submit('/calendar/subscription', {}),
    submit('/calendar/subscription/regenerate'),
    submit('/calendar/subscription/regenerate-ics'),
]
const DRIVE = [
    open('/drive/assets'),
    open('/drive/assets?mimeType=image&folderId=compare-folder-photos&sort=name&order=asc&size=5'),
    open('/drive/assets?sort=nothing&order=nothing'),
    open('/drive/assets/1'),
    open('/drive/assets/2?flash=ok'),
    open('/drive/assets/6'),
    submit('/drive/assets/1/update', { isPublic: 'true', returnTo: '/manage/drive/assets' }),
    submit('/drive/assets/2/update', { originalName: '새 이름.png', folderId: '', returnTo: '/manage/drive/assets/2' }),
    submit('/drive/assets/2/update', { originalName: '새 이름.png', folderId: 'nothing' }),
    submit('/drive/assets/6/update', { isPublic: 'true' }),
    submit('/drive/assets/1/delete'),
    submit('/drive/assets/999/delete', { returnTo: 'https://evil.test' }),
    open('/drive/folders'),
    open('/drive/folders?parentId=compare-folder-work'),
    open('/drive/folders?parentId=nothing'),
    submit('/drive/folders', { name: ' 새 폴더 ', parentId: '', returnParentId: '' }),
    submit('/drive/folders', { name: '하위', parentId: 'compare-folder-work', returnParentId: 'compare-folder-work' }),
    submit('/drive/folders', { name: ' ', returnParentId: 'compare-folder-work' }),
    submit('/drive/folders/compare-folder-photos/update', { name: '사진들', parentId: '' }),
    submit('/drive/folders/compare-folder-work/update', { name: '', parentId: 'compare-folder-work' }),
    submit('/drive/folders/nothing/update', { name: '이름' }),
    submit('/drive/folders/compare-folder-photos/delete', { returnParentId: 'compare-folder-work' }),
    submit('/drive/folders/nothing/delete'),
]

export const managePagesSuite: CompareSuite = {
    name: 'manage-pages',
    mongo: {},
    upstream: AI_UPSTREAM,
    cases: [...ACCOUNT, ...AI, ...SPOTIFY, ...RESUMES, ...CALENDAR, ...DRIVE].map((page) => ({
        ...page,
        normalize: [...(page.normalize ?? []), ...NEW_IDS],
    })),
}
