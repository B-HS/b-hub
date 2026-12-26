import { CRON_SECRET } from '../config'
import type { Actor } from '../session'
import {
    JOB_STATEMENTS,
    type CapturedResponse,
    type CompareCase,
    type CompareSuite,
    type Normalizer,
    type RequestSpec,
    type Saved,
    type UpstreamFixture,
} from '../types'

const ASSETS = '/api/drive/assets'
const FOLDERS = '/api/drive/folders'
const LIFECYCLE = '/api/drive/lifecycle'
const TOKEN_REQUESTS = /oauth2\.googleapis\.com\/token/
const UPLOAD_SERVER = { authorization: `Bearer ${CRON_SECRET}` }
const PNG = Buffer.from('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==', 'base64')
const GUARD_FIRST = { status: 401, reason: '가드가 본문 검증보다 먼저' }
const COUNTS_LESS = { status: 200, reason: '실패했거나 하루가 지난 업로드는 사용량에서 뺀다' }
const STORAGE_FIRST = { status: 200, reason: '저장소를 Google Drive 보다 먼저 읽는다' }
const ESCAPED_ADDRESS = { status: 200, reason: '공개 주소의 경로를 인코딩한다' }
const NEW_ADDRESS = { status: 200, reason: '비공개로 바꾼 파일은 새 키로 옮긴다' }

/** What the new hub adds to every file. */
const FILE_ADDITIONS = ['kind', 'publicUrl']
const FILE_FIELDS = [
    ...FILE_ADDITIONS,
    ...['originalName', 'mimeType', 'sizeBytes', 'folderId', 'isPublic', 'storageTiers', 'uploadStatus', 'thumbnail', 'createdAt', 'updatedAt'],
]
const FOLDER_FIELDS = ['userId', 'parentId', 'name', 'createdAt', 'updatedAt']
const MAX_LISTED = 20

const QUOTA_STATEMENTS = { count: 1, reason: 'Google Drive 의 연결을 확인한다' }

const inData = (fields: string[]) => fields.map((field) => `body.data.${field}`)
const LIST: Partial<CompareCase> = {
    additions: Array.from({ length: MAX_LISTED }, (_, index) => FILE_ADDITIONS.map((field) => `body.data[${index}].${field}`)).flat(),
}
/** Opening a file is no change of it, so the new hub leaves the time of the last change alone. */
const OPENED: Partial<CompareCase> = { additions: inData([...FILE_ADDITIONS, 'accessCount']), ignoredTables: ['cloud_assets'] }
const CHANGED: Partial<CompareCase> = {
    additions: inData(FILE_FIELDS),
    extraStatements: { count: 7, reason: '폴더를 확인하는 동안 다른 요청을 막고, 바뀐 파일을 다시 읽는다' },
}
const WRITTEN: Partial<CompareCase> = {
    additions: inData(FOLDER_FIELDS),
    extraStatements: { count: 5, reason: '이름과 위치를 확인하는 동안 다른 요청을 막는다' },
}
const FINISHED: Partial<CompareCase> = { extraStatements: { count: 4, reason: '남은 공간을 다시 세는 동안 다른 요청을 막는다' } }
/** The new hub also deletes from the storage what the record does not know about. */
const LEFTOVERS = /oauth2\.googleapis\.com\/token|^DELETE \/r2\//
/** The new hub also checks as what the upload server has stored a file. */
const IGNORED_REQUESTS = /oauth2\.googleapis\.com\/token|^HEAD \/r2\//
/** The new hub keeps in mind what it could not delete. */
const REJECTED: Partial<CompareCase> = { ignoredTables: ['cloud_assets'] }

const RANDOM: Normalizer[] = [
    { pattern: /(?<=127\.0\.0\.1:)\d+/g, label: 'port' },
    { pattern: /[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}/g, label: 'uuid' },
    { pattern: /^[0-9a-f]{64}$/g, label: 'token' },
    { pattern: /(?<="upload_token":")[0-9a-f]{64}/g, label: 'token' },
    { pattern: /\?(?=[^"]*X-Amz-Signature=)[^"]*/g, label: 'signature' },
    { pattern: /^attachment; filename=.*$/g, label: 'attachment' },
]
const PREVIEW: Normalizer[] = [
    { pattern: /(?<="thumbnail_blob":).*?(?=,"is_public")/g, label: 'preview' },
    { pattern: /^data:image\/webp;base64,UklGR.*$/g, label: 'preview' },
]

const UPSTREAM: UpstreamFixture[] = [
    { match: TOKEN_REQUESTS, body: JSON.stringify({ access_token: 'drive-access', expires_in: 3600 }) },
    { match: /^GET .*files\/gd-3\?alt=media/, body: 'video content', headers: { 'content-type': 'application/octet-stream' } },
    { match: /^GET .*files\/gd-2\?alt=media/, status: 500, body: 'oops' },
    { match: /^DELETE .*files\/gd-2/, status: 404, body: 'gone' },
    { match: /^DELETE .*files\/gd-/, body: '' },
]

const send = (
    name: string,
    method: string,
    path: string,
    json?: unknown,
    actor: Actor | undefined = 'user',
    extra: Partial<RequestSpec> = {},
): CompareCase => ({
    name,
    request: { method, path, ...(json === undefined ? {} : { json }), ...(actor ? { actor } : {}), ...extra },
    normalize: RANDOM,
    ignoredRequests: IGNORED_REQUESTS,
})
const get = (name: string, path: string, actor: Actor | undefined = 'user', extra: Partial<CompareCase> = {}): CompareCase => ({
    ...send(name, 'GET', path, undefined, actor),
    ...extra,
})
const anonymous = (name: string, method: string, path: string, json?: unknown): CompareCase => ({
    name,
    request: { method, path, ...(json === undefined ? {} : { json }) },
})

const callback = (
    name: string,
    path: string,
    createBody: (saved: Saved) => unknown,
    headers: Record<string, string> = UPLOAD_SERVER,
): CompareCase => ({
    name,
    request: (saved) => ({ method: 'POST', path: path.replace('{id}', saved.assetId ?? ''), json: createBody(saved), headers }),
    normalize: RANDOM,
    ignoredRequests: IGNORED_REQUESTS,
})
const NEW_FILE = { originalName: '새 파일.pdf', mimeType: 'application/pdf', sizeBytes: 100, folderId: null, fileHash: 'new-hash' }
const savePrepared = ({ body }: CapturedResponse) => {
    const { data } = JSON.parse(body) as { data?: { assetId: number; uploadToken: string } }
    return { assetId: String(data?.assetId), uploadToken: data?.uploadToken ?? '' }
}
const prepare = (name: string, changes: Record<string, unknown> = {}): CompareCase => ({
    ...send(name, 'POST', `${ASSETS}/prepare`, { ...NEW_FILE, ...changes }),
    save: savePrepared,
    additions: ['body.data.uploadUrl'],
    extraStatements: {
        count: 8,
        reason: '폴더, 같은 파일, 사용량을 따로 읽고 Google Drive 의 연결을 확인한다. 사용량을 세는 동안 다른 요청을 막는다',
    },
})
const complete = (name: string, changes: Record<string, unknown> = {}): CompareCase => ({
    ...callback(name, `${ASSETS}/{id}/complete`, ({ uploadToken }) => ({
        uploadToken,
        fileHash: 'real-hash',
        storageTiers: 'L1,L3',
        gdriveFileId: 'gd-new',
        localPath: null,
        thumbnailBase64: Buffer.from('new thumbnail').toString('base64'),
        sizeBytes: 100,
        ...changes,
    })),
    ...FINISHED,
})

const createForm = (parts: Record<string, string | File>) => () => {
    const form = new FormData()
    for (const [name, value] of Object.entries(parts)) form.append(name, value)
    return form
}
const upload = (name: string, parts: Record<string, string | File>, extra: Partial<CompareCase> = {}): CompareCase => ({
    ...send(name, 'POST', ASSETS, undefined, 'user', { createForm: createForm(parts) }),
    normalize: [...RANDOM, ...PREVIEW],
    extraStatements: { count: 7, reason: '폴더, 같은 파일, 사용량을 따로 읽고, 폴더와 사용량을 다시 확인하는 동안 다른 요청을 막는다' },
    ...extra,
})
const download = (name: string, id: number): CompareCase => ({
    ...get(name, `${ASSETS}/${id}/download`),
    ignoredTables: ['cloud_assets'],
    ignoredRequests: /oauth2\.googleapis\.com\/token|^GET \/r2\//,
})
const cron = (name: string, path: string, method = 'GET', headers: Record<string, string> = UPLOAD_SERVER): CompareCase => ({
    name,
    request: { method, path: `${LIFECYCLE}/${path}`, headers },
    normalize: RANDOM,
    ignoredRequests: IGNORED_REQUESTS,
    ...(path === 'evict-local' ? {} : { extraStatements: JOB_STATEMENTS }),
})

export const driveSuite: CompareSuite = {
    name: 'drive',
    upstream: UPSTREAM,
    cases: [
        ...(
            [
                ['GET', ASSETS],
                ['GET', `${ASSETS}/1`],
                ['DELETE', `${ASSETS}/1`],
                ['GET', `${ASSETS}/1/download`],
                ['GET', '/api/drive/quota'],
                ['GET', FOLDERS],
                ['GET', `${FOLDERS}/compare-folder-docs`],
                ['DELETE', `${FOLDERS}/compare-folder-docs`],
            ] as const
        ).map(([method, path]) => anonymous(`${method} ${path} 비로그인`, method, path)),
        anonymous('폴더 만들기 비로그인', 'POST', FOLDERS, { name: 'a' }),
        { ...anonymous('폴더 만들기 비로그인 잘못된 본문', 'POST', FOLDERS, { name: 1 }), intended: GUARD_FIRST },
        anonymous('준비 비로그인', 'POST', `${ASSETS}/prepare`, NEW_FILE),
        // The new hub hides uploads that broke off a day ago, so this one is finished on both sides before anything is listed.
        {
            ...callback('오래된 전송 끝내기', `${ASSETS}/8/complete`, () => ({ uploadToken: 'token-8', storageTiers: 'L1', sizeBytes: 50 })),
            ...FINISHED,
        },
        ...[
            '',
            '?folderId=root',
            '?folderId=compare-folder-photos',
            '?folderId=unknown',
            '?mimeType=image/',
            '?sort=name&order=asc',
            '?sort=size',
            '?limit=1&page=2',
            '?limit=0',
            '?sort=type',
        ].map((query) => get(`파일 목록 ${query}`, `${ASSETS}${query}`, 'user', LIST)),
        get('파일 상세', `${ASSETS}/1`, 'user', OPENED),
        get('공개 파일 상세', `${ASSETS}/2`, 'user', OPENED),
        get('드라이브에만 있는 파일 상세', `${ASSETS}/3`, 'user', OPENED),
        get('남의 파일 상세', `${ASSETS}/6`),
        get('없는 파일 상세', `${ASSETS}/999`),
        get('숫자가 아닌 파일', `${ASSETS}/abc`),
        get('할당량', '/api/drive/quota', 'user', { intended: COUNTS_LESS }),
        get('할당량 파일 없음', '/api/drive/quota', 'other', { additions: ['body.data.limits'], extraStatements: QUOTA_STATEMENTS }),
        get('폴더 목록', FOLDERS),
        get('폴더 목록 하위', `${FOLDERS}?parentId=compare-folder-docs`),
        get('폴더 목록 남의 폴더', `${FOLDERS}?parentId=compare-folder-admin`),
        get('폴더 상세', `${FOLDERS}/compare-folder-2026`),
        get('폴더 상세 최상위', `${FOLDERS}/compare-folder-docs`),
        get('폴더 상세 남의 폴더', `${FOLDERS}/compare-folder-admin`),
        { ...send('폴더 만들기', 'POST', FOLDERS, { name: '새 폴더' }), ...WRITTEN },
        { ...send('폴더 만들기 하위', 'POST', FOLDERS, { name: '새 폴더', parentId: 'compare-folder-docs' }), ...WRITTEN },
        send('폴더 만들기 중복', 'POST', FOLDERS, { name: '문서', parentId: null }),
        send('폴더 만들기 남의 폴더 아래', 'POST', FOLDERS, { name: 'a', parentId: 'compare-folder-admin' }),
        send('폴더 만들기 빈 이름', 'POST', FOLDERS, { name: '' }),
        { ...send('폴더 이름 바꾸기', 'PATCH', `${FOLDERS}/compare-folder-photos`, { name: '사진' }), ...WRITTEN },
        { ...send('폴더 이름 그대로', 'PATCH', `${FOLDERS}/compare-folder-photos`, { name: '사진' }), ...WRITTEN },
        send('폴더 이름 중복', 'PATCH', `${FOLDERS}/compare-folder-photos`, { name: '문서' }),
        { ...send('폴더 옮기기', 'PATCH', `${FOLDERS}/compare-folder-photos`, { parentId: 'compare-folder-2026' }), ...WRITTEN },
        { ...send('폴더 최상위로', 'PATCH', `${FOLDERS}/compare-folder-photos`, { parentId: null }), ...WRITTEN },
        send('폴더 자기 안으로', 'PATCH', `${FOLDERS}/compare-folder-docs`, { parentId: 'compare-folder-docs' }),
        send('폴더 하위로', 'PATCH', `${FOLDERS}/compare-folder-docs`, { parentId: 'compare-folder-2026' }),
        send('폴더 남의 폴더로', 'PATCH', `${FOLDERS}/compare-folder-docs`, { parentId: 'compare-folder-admin' }),
        send('없는 폴더 바꾸기', 'PATCH', `${FOLDERS}/unknown`, { name: 'a' }),
        { ...send('파일 이름 바꾸기', 'PATCH', `${ASSETS}/1`, { originalName: '../새 "이름".pdf' }), ...CHANGED },
        { ...send('파일 공개', 'PATCH', `${ASSETS}/1`, { isPublic: true }), ...CHANGED },
        { ...send('파일 옮기기', 'PATCH', `${ASSETS}/1`, { folderId: 'compare-folder-docs', isPublic: true }), ...CHANGED },
        { ...send('파일 최상위로', 'PATCH', `${ASSETS}/1`, { folderId: null }), ...CHANGED },
        send('파일 남의 폴더로', 'PATCH', `${ASSETS}/1`, { folderId: 'compare-folder-admin' }),
        send('남의 파일 바꾸기', 'PATCH', `${ASSETS}/6`, { isPublic: true }),
        send('파일 빈 이름', 'PATCH', `${ASSETS}/1`, { originalName: '' }),
        prepare('준비'),
        callback('드라이브 토큰', `${ASSETS}/{id}/gdrive-token`, ({ uploadToken }) => ({ uploadToken })),
        callback('드라이브 토큰 비밀 없음', `${ASSETS}/{id}/gdrive-token`, ({ uploadToken }) => ({ uploadToken }), {}),
        callback('드라이브 토큰 틀린 토큰', `${ASSETS}/{id}/gdrive-token`, () => ({ uploadToken: 'wrong' })),
        callback('드라이브 토큰 없는 파일', `${ASSETS}/999/gdrive-token`, () => ({ uploadToken: 'wrong' })),
        callback('업로드 시작 잘못된 상태', `${ASSETS}/{id}/status`, ({ uploadToken }) => ({ uploadToken, status: 'ready' })),
        callback('업로드 시작 틀린 토큰', `${ASSETS}/{id}/status`, () => ({ uploadToken: 'wrong', status: 'uploading' })),
        callback('업로드 시작 없는 파일', `${ASSETS}/999/status`, () => ({ uploadToken: 'a', status: 'uploading' })),
        callback('업로드 시작', `${ASSETS}/{id}/status`, ({ uploadToken }) => ({ uploadToken, status: 'uploading' }), {
            'x-upload-server-secret': CRON_SECRET,
        }),
        callback('업로드 두 번 시작', `${ASSETS}/{id}/status`, ({ uploadToken }) => ({ uploadToken, status: 'uploading' })),
        callback('업로드 완료 비밀 없음', `${ASSETS}/{id}/complete`, ({ uploadToken }) => ({ uploadToken }), {}),
        // The new hub deletes what no file knows about.
        { ...complete('업로드 완료 틀린 토큰', { uploadToken: 'wrong', gdriveFileId: 'gd-lost' }), ignoredRequests: /oauth2|files\/gd-lost/ },
        complete('업로드 완료'),
        complete('업로드 두 번 완료'),
        prepare('준비 같은 파일', { fileHash: 'real-hash' }),
        { ...prepare('준비 다시', { fileHash: 'hash-4' }), ignoredRequests: LEFTOVERS },
        complete('업로드 완료 실측 크기', { sizeBytes: 150, fileHash: '', storageTiers: 'L1', gdriveFileId: null, thumbnailBase64: null }),
        prepare('준비 해시 없음', { fileHash: '', folderId: 'compare-folder-docs' }),
        { ...complete('업로드 완료 이미 있는 파일', { fileHash: 'hash-1', gdriveFileId: 'gd-copy' }), ...REJECTED },
        prepare('준비 할당량 초과 예정'),
        { ...complete('업로드 완료 할당량 초과', { sizeBytes: 9000, gdriveFileId: 'gd-large' }), ...REJECTED },
        prepare('준비 저장 실패 예정', { fileHash: 'new-hash-2' }),
        complete('업로드 완료 저장 실패', { storageTiers: '', gdriveFileId: null, thumbnailBase64: null, fileHash: 'new-hash-2' }),
        prepare('준비 할당량 초과', { sizeBytes: 9000, fileHash: 'big' }),
        prepare('준비 남의 폴더', { folderId: 'compare-folder-admin', fileHash: 'f' }),
        prepare('준비 실행 파일', { originalName: 'a.exe', fileHash: 'f' }),
        prepare('준비 HTML', { mimeType: 'text/html', fileHash: 'f' }),
        prepare('준비 잘못된 형식', { mimeType: 'pdf', fileHash: 'f' }),
        prepare('준비 크기 0', { sizeBytes: 0, fileHash: 'f' }),
        upload('직접 올리기', { file: new File(['직접 올린 파일'], 'direct.txt', { type: 'text/plain' }), folderId: 'compare-folder-docs' }),
        upload('직접 올리기 한글 이름', { file: new File(['한글 이름'], '직접.txt', { type: 'text/plain' }) }, { intended: ESCAPED_ADDRESS }),
        upload('직접 올리기 그림', { file: new File([PNG], 'a.png', { type: 'image/png' }) }),
        upload('직접 올리기 중복', { file: new File([PNG], 'b.png', { type: 'image/png' }) }),
        upload('직접 올리기 가짜 그림', { file: new File(['text'], 'c.png', { type: 'image/png' }) }),
        upload('직접 올리기 파일 없음', { folderId: 'compare-folder-docs' }),
        upload('직접 올리기 남의 폴더', { file: new File(['a'], 'd.txt', { type: 'text/plain' }), folderId: 'compare-folder-admin' }),
        upload('직접 올리기 할당량 초과', { file: new File(['a'.repeat(9000)], 'e.txt', { type: 'text/plain' }) }),
        get('올린 뒤 목록', `${ASSETS}?folderId=compare-folder-docs`, 'user', LIST),
        download('드라이브에서 내려받기', 3),
        download('드라이브 실패 내려받기', 2),
        download('저장소에 없는 파일 내려받기', 1),
        download('저장된 곳 없는 파일 내려받기', 5),
        get('남의 파일 내려받기', `${ASSETS}/6/download`),
        ...['evict-r2', 'evict-local', 'auto-promote'].map((path) => cron(`${path} 비밀 없음`, path, 'GET', {})),
        cron('미사용 파일 내리기', 'evict-r2'),
        cron('미사용 파일 다시 내리기', 'evict-r2', 'POST'),
        cron('로컬 파일 내리기', 'evict-local'),
        { ...cron('자주 쓰는 파일 올리기', 'auto-promote'), ignoredTables: ['cloud_assets'] },
        cron('자주 쓰는 파일 다시 올리기', 'auto-promote', 'POST'),
        get('올라온 파일 내려받기', `${ASSETS}/3/download`, 'user', { intended: STORAGE_FIRST }),
        send('파일 지우기', 'DELETE', `${ASSETS}/2`),
        { ...send('파일 비공개', 'PATCH', `${ASSETS}/1`, { isPublic: false }), intended: NEW_ADDRESS },
        send('남의 파일 지우기', 'DELETE', `${ASSETS}/6`),
        {
            ...send('폴더 지우기', 'DELETE', `${FOLDERS}/compare-folder-docs`),
            extraStatements: { count: 20, reason: '파일마다 그대로이고 아직 그 폴더에 있는지 확인하며 지우고, 그 사이 들어온 것을 홈으로 옮긴다' },
            ignoredRequests: LEFTOVERS,
        },
        send('남의 폴더 지우기', 'DELETE', `${FOLDERS}/compare-folder-admin`),
        get('지운 뒤 할당량', '/api/drive/quota', 'user', { intended: COUNTS_LESS }),
    ],
}
