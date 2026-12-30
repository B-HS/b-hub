import { SCHEMA_VERSION } from '../memo/document'
import type { HubEndpoint } from './types'

const MEMO = '/api/memo'
/** A page of the administrator. */
const ADMIN_PAGE = '6f1d2c3b-0000-4000-8000-000000000003'
const ADMIN_FOLDER = '6f1d2c3b-0000-4000-8000-000000000005'
const ADMIN_TAG = '6f1d2c3b-0000-4000-8000-000000000006'
const ADMIN_VERSION = '6f1d2c3b-0000-4000-8000-000000000008'

const ADMIN_AUTOMATION = '6f1d2c3b-0000-4000-8000-00000000002f'
const ADMIN_CONNECTION = '6f1d2c3b-0000-4000-8000-000000000030'
const ADMIN_WEBHOOK = '6f1d2c3b-0000-4000-8000-000000000009'
const ADMIN_DATABASE = '6f1d2c3b-0000-4000-8000-000000000013'
const ADMIN_SOURCE = '6f1d2c3b-0000-4000-8000-000000000014'
const ADMIN_ROW = '6f1d2c3b-0000-4000-8000-000000000015'
const ADMIN_PROPERTY = '6f1d2c3b-0000-4000-8000-000000000017'
const ADMIN_RELATION = '6f1d2c3b-0000-4000-8000-000000000025'
const ADMIN_OPTION = '6f1d2c3b-0000-4000-8000-000000000018'
const ADMIN_VIEW = '6f1d2c3b-0000-4000-8000-000000000021'
const ADMIN_SCHEDULE = '6f1d2c3b-0000-4000-8000-000000000023'
const ADMIN_DEVICE = '6f1d2c3b-0000-4000-8000-000000000024'
const ADMIN_KEY = '6f1d2c3b-0000-4000-8000-000000000026'
const ADMIN_SHARED = `${MEMO}/pages/${ADMIN_FOLDER}`
const ADMIN_INVITE = '6f1d2c3b-0000-4000-8000-000000000027'
const ADMIN_REQUEST = '6f1d2c3b-0000-4000-8000-000000000028'
const ADMIN_THREAD = `${MEMO}/threads/6f1d2c3b-0000-4000-8000-000000000029`
const ADMIN_COMMENT = `${MEMO}/comments/6f1d2c3b-0000-4000-8000-00000000002a`
const SEALED = Buffer.alloc(60, 1).toString('base64')
const VAULT = {
    derivation: { algorithm: 'PBKDF2-SHA256', iterations: 600_000, salt: Buffer.alloc(16, 1).toString('base64') },
    wrappedKey: SEALED,
    recoveryKey: SEALED,
}
const FOREIGN_ASK = `${MEMO}/asks/6f1d2c3b-0000-4000-8000-000000000011`
const FOREIGN_FILE = `${MEMO}/files/6f1d2c3b-0000-4000-8000-000000000004`
const FOREIGN_PAGE = `${MEMO}/pages/${ADMIN_PAGE}`

/** Endpoints of the memos. */
export const MEMO_ENDPOINTS: HubEndpoint[] = [
    { method: 'GET', path: `${MEMO}/bootstrap`, access: 'login', foreign: { path: `${MEMO}/bootstrap`, status: 200 } },
    { method: 'GET', path: `${MEMO}/changes`, access: 'login', foreign: { path: `${MEMO}/changes`, status: 200 } },
    // Pages of others in the address change nothing: only what the user does arrives. `memo-live.test.ts` listens to it.
    { method: 'GET', path: `${MEMO}/events`, access: 'login', foreign: 'none' },
    {
        method: 'POST',
        path: `${MEMO}/presence`,
        access: 'login',
        foreign: { path: `${MEMO}/presence`, json: { clientId: crypto.randomUUID(), pageId: ADMIN_PAGE, state: null } },
    },
    {
        method: 'POST',
        path: `${MEMO}/mutations`,
        access: 'login',
        foreign: {
            path: `${MEMO}/mutations`,
            json: { mutations: [{ id: crypto.randomUUID(), type: 'page.trash', pageId: ADMIN_PAGE }] },
            status: 200,
        },
    },
    { method: 'GET', path: `${MEMO}/files`, access: 'login', foreign: { path: `${MEMO}/files?pageId=${ADMIN_PAGE}` } },
    { method: 'GET', path: `${MEMO}/files/:id`, access: 'login', foreign: { path: FOREIGN_FILE } },
    { method: 'PATCH', path: `${MEMO}/files/:id`, access: 'login', foreign: { path: FOREIGN_FILE, json: { name: '이름' } } },
    { method: 'DELETE', path: `${MEMO}/files/:id`, access: 'login', foreign: { path: FOREIGN_FILE } },
    {
        method: 'POST',
        path: `${MEMO}/files/prepare`,
        access: 'login',
        foreign: {
            path: `${MEMO}/files/prepare`,
            json: { id: '6f1d2c3b-0000-4000-8000-000000000004', name: 'a.txt', mimeType: 'text/plain', sizeBytes: 1, fileHash: 'a'.repeat(64) },
            status: 409,
        },
    },
    { method: 'GET', path: `${MEMO}/link-preview`, access: 'login', foreign: 'none' },
    { method: 'GET', path: `${MEMO}/pages`, access: 'login', foreign: { path: `${MEMO}/pages`, status: 200 } },
    { method: 'POST', path: `${MEMO}/pages`, access: 'login', foreign: { path: `${MEMO}/pages`, json: { parentId: ADMIN_PAGE } } },
    {
        method: 'POST',
        path: `${MEMO}/pages/query`,
        access: 'login',
        foreign: {
            path: `${MEMO}/pages/query`,
            json: { filter: { conditions: [{ field: 'folder', operator: 'any_of', value: ['6f1d2c3b-0000-4000-8000-000000000002'] }] } },
            status: 200,
        },
    },
    {
        method: 'POST',
        path: `${MEMO}/pages/:id/convert`,
        access: 'login',
        foreign: { path: `${MEMO}/pages/${ADMIN_FOLDER}/convert`, json: { tag: '태그' } },
    },
    { method: 'PUT', path: `${MEMO}/pages/:id/state`, access: 'login', foreign: { path: `${FOREIGN_PAGE}/state`, json: { isVisited: true } } },
    { method: 'POST', path: `${MEMO}/quick-notes`, access: 'login', foreign: 'none' },
    { method: 'GET', path: `${MEMO}/quick-notes/lookup`, access: 'login', foreign: 'none' },
    { method: 'GET', path: `${MEMO}/search`, access: 'login', foreign: { path: `${MEMO}/search?q=memo`, status: 200 } },
    { method: 'GET', path: `${MEMO}/settings`, access: 'login', foreign: 'none' },
    { method: 'PATCH', path: `${MEMO}/settings`, access: 'login', foreign: 'none' },
    { method: 'GET', path: `${MEMO}/tags`, access: 'login', foreign: { path: `${MEMO}/tags`, status: 200 } },
    { method: 'PATCH', path: `${MEMO}/tags/:id`, access: 'login', foreign: { path: `${MEMO}/tags/${ADMIN_TAG}`, json: { name: '이름' } } },
    {
        method: 'POST',
        path: `${MEMO}/tags/delete`,
        access: 'login',
        foreign: { path: `${MEMO}/tags/delete`, json: { ids: [ADMIN_TAG] }, status: 200 },
    },
    { method: 'GET', path: `${MEMO}/pages/:id`, access: 'login', foreign: { path: FOREIGN_PAGE } },
    { method: 'GET', path: `${MEMO}/pages/:id/backlinks`, access: 'login', foreign: { path: `${FOREIGN_PAGE}/backlinks` } },
    { method: 'GET', path: `${MEMO}/pages/:id/blocks`, access: 'login', foreign: { path: `${FOREIGN_PAGE}/blocks` } },
    { method: 'GET', path: `${MEMO}/pages/:id/document`, access: 'login', foreign: { path: `${FOREIGN_PAGE}/document` } },
    { method: 'GET', path: `${MEMO}/pages/:id/markdown`, access: 'login', foreign: { path: `${FOREIGN_PAGE}/markdown` } },
    {
        method: 'POST',
        path: `${MEMO}/pages/:id/document/updates`,
        access: 'login',
        foreign: { path: `${FOREIGN_PAGE}/document/updates`, json: { id: crypto.randomUUID(), schemaVersion: SCHEMA_VERSION, update: 'AAA=' } },
    },
    { method: 'POST', path: `${MEMO}/pages/:id/duplicate`, access: 'login', foreign: { path: `${FOREIGN_PAGE}/duplicate`, json: {} } },
    { method: 'POST', path: `${MEMO}/pages/:id/blocks`, access: 'login', foreign: { path: `${FOREIGN_PAGE}/blocks`, json: { markdown: '글' } } },
    {
        method: 'POST',
        path: `${MEMO}/pages/:id/blocks/move`,
        access: 'login',
        foreign: { path: `${FOREIGN_PAGE}/blocks/move`, json: { blockIds: ['c'] } },
    },
    {
        method: 'PATCH',
        path: `${MEMO}/pages/:id/blocks/:blockId`,
        access: 'login',
        foreign: { path: `${FOREIGN_PAGE}/blocks/a`, json: { text: '글' } },
    },
    { method: 'DELETE', path: `${MEMO}/pages/:id/blocks/:blockId`, access: 'login', foreign: { path: `${FOREIGN_PAGE}/blocks/b` } },
    { method: 'PUT', path: `${MEMO}/pages/:id/markdown`, access: 'login', foreign: { path: `${FOREIGN_PAGE}/markdown`, json: { markdown: '글' } } },
    { method: 'PATCH', path: `${MEMO}/pages/:id/markdown`, access: 'login', foreign: { path: `${FOREIGN_PAGE}/markdown`, json: { append: '글' } } },
    { method: 'PATCH', path: `${MEMO}/pages/:id`, access: 'login', foreign: { path: FOREIGN_PAGE, json: { title: '이름' } } },
    { method: 'POST', path: `${MEMO}/pages/:id/move`, access: 'login', foreign: { path: `${FOREIGN_PAGE}/move`, json: { parentId: null } } },
    { method: 'POST', path: `${MEMO}/pages/:id/trash`, access: 'login', foreign: { path: `${FOREIGN_PAGE}/trash` } },
    { method: 'POST', path: `${MEMO}/pages/:id/restore`, access: 'login', foreign: { path: `${FOREIGN_PAGE}/restore` } },
    { method: 'DELETE', path: `${MEMO}/pages/:id`, access: 'login', foreign: { path: `${MEMO}/pages/6f1d2c3b-0000-4000-8000-000000000007` } },
    { method: 'DELETE', path: `${MEMO}/trash`, access: 'login', foreign: { path: `${MEMO}/trash`, status: 200 } },
    { method: 'POST', path: `${MEMO}/pages/:id/archive`, access: 'login', foreign: { path: `${FOREIGN_PAGE}/archive` } },
    { method: 'POST', path: `${MEMO}/pages/:id/unarchive`, access: 'login', foreign: { path: `${FOREIGN_PAGE}/unarchive` } },
    { method: 'GET', path: `${MEMO}/public`, access: 'public' },
    { method: 'GET', path: `${MEMO}/public/:slug`, access: 'public' },
    { method: 'GET', path: `${MEMO}/public/:slug/pages/:id`, access: 'public' },
    { method: 'GET', path: `${MEMO}/public/:slug/files/:fileId`, access: 'public' },
    { method: 'POST', path: `${MEMO}/public/:slug/query/:viewId`, access: 'public' },
    { method: 'POST', path: `${MEMO}/public/:slug/views`, access: 'public' },
    { method: 'GET', path: `${MEMO}/pages/:id/views`, access: 'login', foreign: { path: `${FOREIGN_PAGE}/views` } },
    { method: 'GET', path: `${MEMO}/mcp`, access: 'login', foreign: 'none', isMethodRefused: true },
    {
        method: 'POST',
        path: `${MEMO}/mcp`,
        access: 'login',
        foreign: {
            path: `${MEMO}/mcp`,
            json: { jsonrpc: '2.0', id: 1, method: 'tools/call', params: { name: 'trash_memo', arguments: { id: ADMIN_PAGE } } },
            status: 200,
        },
    },
    { method: 'GET', path: `${MEMO}/forms/:id`, access: 'public' },
    { method: 'POST', path: `${MEMO}/forms/:id/answers`, access: 'public' },
    {
        method: 'POST',
        path: `${MEMO}/pages/:id/blocks/:blockId/convert`,
        access: 'login',
        foreign: { path: `${FOREIGN_PAGE}/blocks/block-1/convert`, json: { kind: 'database' }, ownerIsRefused: '시험 자료의 메모에 표가 없다' },
    },
    { method: 'POST', path: `${MEMO}/public/:slug/duplicate`, access: 'login', foreign: 'none' },
    { method: 'GET', path: `${MEMO}/publications`, access: 'login', foreign: { path: `${MEMO}/publications`, status: 200 } },
    { method: 'GET', path: `${MEMO}/publications/slug-check`, access: 'login', foreign: 'none' },
    { method: 'PUT', path: `${MEMO}/pages/:id/publication`, access: 'login', foreign: { path: `${FOREIGN_PAGE}/publication`, json: {} } },
    { method: 'DELETE', path: `${MEMO}/pages/:id/publication`, access: 'login', foreign: { path: `${FOREIGN_PAGE}/publication` } },
    { method: 'POST', path: `${MEMO}/passages`, access: 'login', foreign: { path: `${MEMO}/passages`, json: { query: '관리자의 글' }, status: 200 } },
    { method: 'GET', path: `${MEMO}/rag/settings`, access: 'login', foreign: { path: `${MEMO}/rag/settings`, status: 200 } },
    { method: 'PUT', path: `${MEMO}/rag/settings`, access: 'login', foreign: 'none' },
    { method: 'GET', path: `${MEMO}/rag/model`, access: ['admin'] },
    { method: 'PUT', path: `${MEMO}/rag/model`, access: ['admin'] },
    { method: 'POST', path: `${MEMO}/rag/work`, access: ['admin'] },
    { method: 'PUT', path: `${MEMO}/rag/results`, access: ['admin'] },
    { method: 'GET', path: `${MEMO}/embeddings/pending`, access: 'login', foreign: 'none' },
    { method: 'PUT', path: `${MEMO}/embeddings`, access: 'login', foreign: 'none' },
    { method: 'GET', path: `${MEMO}/asks`, access: 'login', foreign: { path: `${MEMO}/asks`, status: 200 } },
    { method: 'POST', path: `${MEMO}/asks`, access: 'login', foreign: 'none' },
    { method: 'PATCH', path: `${MEMO}/asks/:id`, access: 'login', foreign: { path: FOREIGN_ASK, json: { title: '제목' } } },
    { method: 'DELETE', path: `${MEMO}/asks/:id`, access: 'login', foreign: { path: FOREIGN_ASK } },
    { method: 'GET', path: `${MEMO}/asks/:id/messages`, access: 'login', foreign: { path: `${FOREIGN_ASK}/messages` } },
    // Costs whoever asks something, so the owner does not send it either.
    { method: 'POST', path: `${MEMO}/asks/:id/messages`, access: 'login', foreign: 'none' },
    {
        method: 'POST',
        path: `${MEMO}/asks/:id/prompt`,
        access: 'login',
        foreign: { path: `${FOREIGN_ASK}/prompt`, json: { content: '관리자의 글' } },
    },
    {
        method: 'POST',
        path: `${MEMO}/asks/:id/answers`,
        access: 'login',
        foreign: { path: `${FOREIGN_ASK}/answers`, json: { question: '질문', content: '답', modelId: 'local' } },
    },
    { method: 'GET', path: `${MEMO}/pages/:id/automations`, access: 'login', foreign: { path: `${FOREIGN_PAGE}/automations` } },
    {
        method: 'POST',
        path: `${MEMO}/automations`,
        access: 'login',
        foreign: {
            path: `${MEMO}/automations`,
            json: { pageId: ADMIN_PAGE, name: '이름', trigger: { type: 'button' }, actions: [] },
        },
    },
    {
        method: 'PATCH',
        path: `${MEMO}/automations/:id`,
        access: 'login',
        foreign: { path: `${MEMO}/automations/${ADMIN_AUTOMATION}`, json: { name: '이름' } },
    },
    { method: 'DELETE', path: `${MEMO}/automations/:id`, access: 'login', foreign: { path: `${MEMO}/automations/${ADMIN_AUTOMATION}` } },
    {
        method: 'POST',
        path: `${MEMO}/automations/:id/run`,
        access: 'login',
        foreign: { path: `${MEMO}/automations/${ADMIN_AUTOMATION}/run`, json: {} },
    },
    { method: 'GET', path: `${MEMO}/calendar`, access: 'login', foreign: { path: `${MEMO}/calendar`, status: 200 } },
    { method: 'GET', path: `${MEMO}/pages/:id/connections`, access: 'login', foreign: { path: `${FOREIGN_PAGE}/connections` } },
    {
        method: 'POST',
        path: `${MEMO}/pages/:id/connections`,
        access: 'login',
        foreign: { path: `${FOREIGN_PAGE}/connections`, json: { id: crypto.randomUUID(), kind: 'event', uid: 'admin-5' } },
    },
    { method: 'DELETE', path: `${MEMO}/connections/:id`, access: 'login', foreign: { path: `${MEMO}/connections/${ADMIN_CONNECTION}` } },
    {
        method: 'POST',
        path: `${MEMO}/connections/query`,
        access: 'login',
        foreign: { path: `${MEMO}/connections/query`, json: { kind: 'event', targets: ['admin-5'] }, status: 200 },
    },
    {
        method: 'POST',
        path: `${MEMO}/clips`,
        access: 'login',
        foreign: { path: `${MEMO}/clips`, json: { page: { id: crypto.randomUUID() }, target: { kind: 'event', uid: 'admin-5' } } },
    },
    { method: 'POST', path: `${MEMO}/pages/:id/blog-draft`, access: ['admin', 'editor'], sites: ['memo'], foreign: 'none' },
    { method: 'GET', path: `${MEMO}/webhooks`, access: 'login', foreign: { path: `${MEMO}/webhooks`, status: 200 } },
    { method: 'POST', path: `${MEMO}/webhooks`, access: 'login', foreign: 'none' },
    {
        method: 'PATCH',
        path: `${MEMO}/webhooks/:id`,
        access: 'login',
        foreign: { path: `${MEMO}/webhooks/${ADMIN_WEBHOOK}`, json: { name: '이름' } },
    },
    { method: 'DELETE', path: `${MEMO}/webhooks/:id`, access: 'login', foreign: { path: `${MEMO}/webhooks/${ADMIN_WEBHOOK}` } },
    { method: 'POST', path: `${MEMO}/webhooks/:id/secret`, access: 'login', foreign: 'none' },
    { method: 'POST', path: `${MEMO}/webhooks/:id/test`, access: 'login', foreign: { path: `${MEMO}/webhooks/${ADMIN_WEBHOOK}/test` } },
    { method: 'GET', path: `${MEMO}/webhooks/:id/deliveries`, access: 'login', foreign: { path: `${MEMO}/webhooks/${ADMIN_WEBHOOK}/deliveries` } },
    {
        method: 'POST',
        path: `${MEMO}/webhook-deliveries/:id/redeliver`,
        access: 'login',
        foreign: { path: `${MEMO}/webhook-deliveries/6f1d2c3b-0000-4000-8000-000000000010/redeliver` },
    },
    { method: 'GET', path: `${MEMO}/pages/:id/history`, access: 'login', foreign: { path: `${FOREIGN_PAGE}/history` } },
    { method: 'GET', path: `${MEMO}/pages/:id/versions`, access: 'login', foreign: { path: `${FOREIGN_PAGE}/versions` } },
    { method: 'POST', path: `${MEMO}/pages/:id/versions`, access: 'login', foreign: { path: `${FOREIGN_PAGE}/versions`, json: { name: '이름' } } },
    { method: 'GET', path: `${MEMO}/pages/:id/versions/:versionId`, access: 'login', foreign: { path: `${FOREIGN_PAGE}/versions/${ADMIN_VERSION}` } },
    {
        method: 'PATCH',
        path: `${MEMO}/pages/:id/versions/:versionId`,
        access: 'login',
        foreign: { path: `${FOREIGN_PAGE}/versions/${ADMIN_VERSION}`, json: { name: '이름' } },
    },
    {
        method: 'DELETE',
        path: `${MEMO}/pages/:id/versions/:versionId`,
        access: 'login',
        foreign: { path: `${FOREIGN_PAGE}/versions/${ADMIN_VERSION}` },
    },
    {
        method: 'GET',
        path: `${MEMO}/pages/:id/versions/:versionId/markdown`,
        access: 'login',
        foreign: { path: `${FOREIGN_PAGE}/versions/${ADMIN_VERSION}/markdown` },
    },
    {
        method: 'POST',
        path: `${MEMO}/pages/:id/versions/:versionId/restore`,
        access: 'login',
        foreign: { path: `${FOREIGN_PAGE}/versions/${ADMIN_VERSION}/restore`, json: {} },
    },
    { method: 'GET', path: `${MEMO}/databases/:id`, access: 'login', foreign: { path: `${MEMO}/databases/${ADMIN_DATABASE}` } },
    {
        method: 'POST',
        path: `${MEMO}/databases/:id/sources`,
        access: 'login',
        foreign: { path: `${MEMO}/databases/${ADMIN_DATABASE}/sources`, json: { title: '소스' } },
    },
    { method: 'PATCH', path: `${MEMO}/sources/:id`, access: 'login', foreign: { path: `${MEMO}/sources/${ADMIN_SOURCE}`, json: { title: '소스' } } },
    { method: 'DELETE', path: `${MEMO}/sources/:id`, access: 'login', foreign: { path: `${MEMO}/sources/${ADMIN_SOURCE}` } },
    {
        method: 'POST',
        path: `${MEMO}/sources/:id/move`,
        access: 'login',
        foreign: { path: `${MEMO}/sources/${ADMIN_SOURCE}/move`, json: { databaseId: ADMIN_DATABASE } },
    },
    { method: 'POST', path: `${MEMO}/sources/:id/restore`, access: 'login', foreign: { path: `${MEMO}/sources/${ADMIN_SOURCE}/restore` } },
    {
        method: 'POST',
        path: `${MEMO}/sources/:id/properties`,
        access: 'login',
        foreign: { path: `${MEMO}/sources/${ADMIN_SOURCE}/properties`, json: { name: '속성', type: 'text' } },
    },
    {
        method: 'PATCH',
        path: `${MEMO}/sources/:id/values`,
        access: 'login',
        foreign: { path: `${MEMO}/sources/${ADMIN_SOURCE}/values`, json: { rows: [{ pageId: ADMIN_ROW, values: { [ADMIN_PROPERTY]: null } }] } },
    },
    {
        method: 'PATCH',
        path: `${MEMO}/properties/:id`,
        access: 'login',
        foreign: { path: `${MEMO}/properties/${ADMIN_PROPERTY}`, json: { name: '속성' } },
    },
    { method: 'DELETE', path: `${MEMO}/properties/:id`, access: 'login', foreign: { path: `${MEMO}/properties/${ADMIN_PROPERTY}` } },
    {
        method: 'POST',
        path: `${MEMO}/properties/:id/type`,
        access: 'login',
        foreign: { path: `${MEMO}/properties/${ADMIN_PROPERTY}/type`, json: { type: 'text' } },
    },
    {
        method: 'PUT',
        path: `${MEMO}/properties/:id/type`,
        access: 'login',
        foreign: { path: `${MEMO}/properties/${ADMIN_PROPERTY}/type`, json: { type: 'text' } },
    },
    { method: 'POST', path: `${MEMO}/properties/:id/restore`, access: 'login', foreign: { path: `${MEMO}/properties/${ADMIN_PROPERTY}/restore` } },
    {
        method: 'POST',
        path: `${MEMO}/properties/:id/duplicate`,
        access: 'login',
        foreign: { path: `${MEMO}/properties/${ADMIN_PROPERTY}/duplicate`, json: {} },
    },
    {
        method: 'POST',
        path: `${MEMO}/properties/:id/options`,
        access: 'login',
        foreign: { path: `${MEMO}/properties/${ADMIN_PROPERTY}/options`, json: { name: '선택지' } },
    },
    { method: 'PATCH', path: `${MEMO}/options/:id`, access: 'login', foreign: { path: `${MEMO}/options/${ADMIN_OPTION}`, json: { name: '선택지' } } },
    { method: 'DELETE', path: `${MEMO}/options/:id`, access: 'login', foreign: { path: `${MEMO}/options/${ADMIN_OPTION}` } },
    {
        method: 'PATCH',
        path: `${MEMO}/pages/:id/values`,
        access: 'login',
        foreign: { path: `${MEMO}/pages/${ADMIN_ROW}/values`, json: { values: { [ADMIN_PROPERTY]: null } } },
    },
    {
        method: 'GET',
        path: `${MEMO}/pages/:id/values/:propertyId`,
        access: 'login',
        foreign: { path: `${MEMO}/pages/${ADMIN_ROW}/values/${ADMIN_RELATION}` },
    },
    {
        method: 'PATCH',
        path: `${MEMO}/pages/:id/values/:propertyId`,
        access: 'login',
        foreign: { path: `${MEMO}/pages/${ADMIN_ROW}/values/${ADMIN_RELATION}`, json: { add: [ADMIN_ROW] } },
    },
    {
        method: 'POST',
        path: `${MEMO}/formulas/check`,
        access: 'login',
        foreign: { path: `${MEMO}/formulas/check`, json: { sourceId: ADMIN_SOURCE, expression: '1 + 1' } },
    },
    { method: 'GET', path: `${MEMO}/sources/:id/templates`, access: 'login', foreign: { path: `${MEMO}/sources/${ADMIN_SOURCE}/templates` } },
    { method: 'GET', path: `${MEMO}/sources/:id/csv`, access: 'login', foreign: { path: `${MEMO}/sources/${ADMIN_SOURCE}/csv` } },
    {
        method: 'POST',
        path: `${MEMO}/sources/:id/csv`,
        access: 'login',
        foreign: { path: `${MEMO}/sources/${ADMIN_SOURCE}/csv`, json: { csv: 'a\n1' } },
    },
    { method: 'GET', path: `${MEMO}/my-tasks`, access: 'login', foreign: { path: `${MEMO}/my-tasks`, status: 200 } },
    {
        method: 'POST',
        path: `${MEMO}/pages/import`,
        access: 'login',
        foreign: { path: `${MEMO}/pages/import`, json: { pages: [{ parentId: ADMIN_FOLDER, title: '이름' }] }, status: 200 },
    },
    {
        method: 'POST',
        path: `${MEMO}/pages/export`,
        access: 'login',
        foreign: { path: `${MEMO}/pages/export`, json: { ids: [ADMIN_PAGE] }, status: 200 },
    },
    { method: 'GET', path: `${MEMO}/pages/:id/access`, access: 'login', foreign: { path: `${FOREIGN_PAGE}/access` } },
    {
        method: 'PUT',
        path: `${MEMO}/pages/:id/access/:userId`,
        access: 'login',
        foreign: { path: `${ADMIN_SHARED}/access/compare-user-other`, json: { role: 'editor' } },
    },
    { method: 'DELETE', path: `${MEMO}/pages/:id/access/:userId`, access: 'login', foreign: { path: `${ADMIN_SHARED}/access/compare-user-other` } },
    {
        method: 'PUT',
        path: `${MEMO}/pages/:id/inheritance`,
        access: 'login',
        foreign: { path: `${ADMIN_SHARED}/inheritance`, json: { inherits: false } },
    },
    { method: 'POST', path: `${MEMO}/pages/:id/invites`, access: 'login', foreign: { path: `${ADMIN_SHARED}/invites`, json: { role: 'viewer' } } },
    // Everybody may ask, and the owner is told of it. The answer is the same for a page that is not there.
    { method: 'POST', path: `${MEMO}/pages/:id/access-requests`, access: 'login', foreign: 'none' },
    {
        method: 'POST',
        path: `${MEMO}/access-requests/:id`,
        access: 'login',
        foreign: { path: `${MEMO}/access-requests/${ADMIN_REQUEST}`, json: { role: 'viewer' } },
    },
    // Nobody is invited in the sample data, so everybody hears the same. The tests of the hub send invites and look who sees them.
    { method: 'GET', path: `${MEMO}/invites`, access: 'login', foreign: 'none' },
    // Belongs to whoever is invited, who changes the page of somebody else by it.
    { method: 'POST', path: `${MEMO}/invites/accept`, access: 'login', foreign: 'none' },
    { method: 'DELETE', path: `${MEMO}/invites/:id`, access: 'login', foreign: { path: `${MEMO}/invites/${ADMIN_INVITE}` } },
    { method: 'GET', path: `${MEMO}/pages/:id/threads`, access: 'login', foreign: { path: `${FOREIGN_PAGE}/threads` } },
    {
        method: 'POST',
        path: `${MEMO}/pages/:id/threads`,
        access: 'login',
        foreign: { path: `${FOREIGN_PAGE}/threads`, json: { comment: { text: '댓글' } } },
    },
    { method: 'GET', path: `${MEMO}/threads/:id`, access: 'login', foreign: { path: ADMIN_THREAD } },
    { method: 'PATCH', path: `${MEMO}/threads/:id`, access: 'login', foreign: { path: ADMIN_THREAD, json: { isResolved: true } } },
    { method: 'DELETE', path: `${MEMO}/threads/:id`, access: 'login', foreign: { path: ADMIN_THREAD } },
    { method: 'POST', path: `${MEMO}/threads/:id/comments`, access: 'login', foreign: { path: `${ADMIN_THREAD}/comments`, json: { text: '답글' } } },
    { method: 'PATCH', path: `${MEMO}/comments/:id`, access: 'login', foreign: { path: ADMIN_COMMENT, json: { text: '댓글' } } },
    { method: 'DELETE', path: `${MEMO}/comments/:id`, access: 'login', foreign: { path: ADMIN_COMMENT } },
    { method: 'PUT', path: `${MEMO}/comments/:id/reactions/:emoji`, access: 'login', foreign: { path: `${ADMIN_COMMENT}/reactions/ok` } },
    { method: 'DELETE', path: `${MEMO}/comments/:id/reactions/:emoji`, access: 'login', foreign: { path: `${ADMIN_COMMENT}/reactions/ok` } },
    { method: 'GET', path: `${MEMO}/vault`, access: 'login', foreign: { path: `${MEMO}/vault`, status: 200 } },
    { method: 'POST', path: `${MEMO}/vault`, access: 'login', foreign: 'none' },
    { method: 'PATCH', path: `${MEMO}/vault`, access: 'login', foreign: { path: `${MEMO}/vault`, json: { ...VAULT, revision: 1 } } },
    { method: 'POST', path: `${MEMO}/vault/reset`, access: 'login', foreign: 'none' },
    {
        method: 'POST',
        path: `${MEMO}/pages/:id/lock`,
        access: 'login',
        foreign: {
            path: `${MEMO}/pages/${ADMIN_ROW}/lock`,
            json: { encryption: { keyId: ADMIN_KEY, wrappedKey: SEALED }, revision: 0, content: SEALED },
        },
    },
    {
        method: 'PUT',
        path: `${MEMO}/pages/:id/document`,
        access: 'login',
        foreign: {
            path: `${FOREIGN_PAGE}/document`,
            json: { content: SEALED },
            headers: { 'if-match': '1' },
            ownerIsRefused: '시험 자료의 메모는 잠겨 있지 않다',
        },
    },
    {
        method: 'POST',
        path: `${MEMO}/pages/:id/unlock`,
        access: 'login',
        foreign: {
            path: `${FOREIGN_PAGE}/unlock`,
            json: { revision: 1, schemaVersion: 2, update: 'AAA=' },
            ownerIsRefused: '시험 자료의 메모는 잠겨 있지 않다',
        },
    },
    { method: 'GET', path: `${MEMO}/schedules`, access: 'login', foreign: { path: `${MEMO}/schedules`, status: 200 } },
    { method: 'POST', path: `${MEMO}/schedules/:id/complete`, access: 'login', foreign: { path: `${MEMO}/schedules/${ADMIN_SCHEDULE}/complete` } },
    {
        method: 'POST',
        path: `${MEMO}/schedules/:id/snooze`,
        access: 'login',
        foreign: { path: `${MEMO}/schedules/${ADMIN_SCHEDULE}/snooze`, json: { until: new Date(Date.now() + 3_600_000).toISOString() } },
    },
    {
        method: 'PUT',
        path: `${MEMO}/pages/:id/recurrence`,
        access: 'login',
        foreign: {
            path: `${MEMO}/pages/${ADMIN_ROW}/recurrence`,
            json: { startsAt: '2030-01-01T00:00:00.000Z', repeat: { freq: 'DAILY' } },
            ownerIsRefused: '시험 자료의 행은 템플릿이 아니다',
        },
    },
    {
        method: 'DELETE',
        path: `${MEMO}/pages/:id/recurrence`,
        access: 'login',
        foreign: { path: `${MEMO}/pages/${ADMIN_ROW}/recurrence`, ownerIsRefused: '시험 자료의 행은 템플릿이 아니다' },
    },
    { method: 'GET', path: `${MEMO}/notifications`, access: 'login', foreign: { path: `${MEMO}/notifications`, status: 200 } },
    {
        method: 'POST',
        path: `${MEMO}/notifications/read`,
        access: 'login',
        foreign: { path: `${MEMO}/notifications/read`, json: { ids: [1] }, status: 200 },
    },
    {
        method: 'POST',
        path: `${MEMO}/notifications/archive`,
        access: 'login',
        foreign: { path: `${MEMO}/notifications/archive`, json: { ids: [1] }, status: 200 },
    },
    { method: 'GET', path: `${MEMO}/devices`, access: 'login', foreign: { path: `${MEMO}/devices`, status: 200 } },
    {
        method: 'PUT',
        path: `${MEMO}/devices/:id`,
        access: 'login',
        foreign: { path: `${MEMO}/devices/${ADMIN_DEVICE}`, json: { platform: 'web' }, status: 409 },
    },
    { method: 'DELETE', path: `${MEMO}/devices/:id`, access: 'login', foreign: { path: `${MEMO}/devices/${ADMIN_DEVICE}` } },
    { method: 'POST', path: `${MEMO}/devices/:id/test`, access: 'login', foreign: { path: `${MEMO}/devices/${ADMIN_DEVICE}/test` } },
    { method: 'POST', path: `${MEMO}/sources/:id/query`, access: 'login', foreign: { path: `${MEMO}/sources/${ADMIN_SOURCE}/query`, json: {} } },
    {
        method: 'POST',
        path: `${MEMO}/views`,
        access: 'login',
        foreign: { path: `${MEMO}/views`, json: { pageId: ADMIN_DATABASE, sourceId: ADMIN_SOURCE, type: 'table' } },
    },
    { method: 'PATCH', path: `${MEMO}/views/:id`, access: 'login', foreign: { path: `${MEMO}/views/${ADMIN_VIEW}`, json: { name: '보기' } } },
    { method: 'DELETE', path: `${MEMO}/views/:id`, access: 'login', foreign: { path: `${MEMO}/views/${ADMIN_VIEW}` } },
    { method: 'POST', path: `${MEMO}/views/:id/duplicate`, access: 'login', foreign: { path: `${MEMO}/views/${ADMIN_VIEW}/duplicate`, json: {} } },
    {
        method: 'PUT',
        path: `${MEMO}/views/:id/preference`,
        access: 'login',
        foreign: { path: `${MEMO}/views/${ADMIN_VIEW}/preference`, json: { sorts: [] } },
    },
    { method: 'DELETE', path: `${MEMO}/views/:id/preference`, access: 'login', foreign: { path: `${MEMO}/views/${ADMIN_VIEW}/preference` } },
]
