import { SCHEMA_VERSION } from '../memo/document'
import type { HubEndpoint } from './types'

const MEMO = '/api/memo'
/** A page of the administrator. */
const ADMIN_PAGE = '6f1d2c3b-0000-4000-8000-000000000003'
const ADMIN_FOLDER = '6f1d2c3b-0000-4000-8000-000000000005'
const ADMIN_TAG = '6f1d2c3b-0000-4000-8000-000000000006'
const ADMIN_VERSION = '6f1d2c3b-0000-4000-8000-000000000008'

const ADMIN_WEBHOOK = '6f1d2c3b-0000-4000-8000-000000000009'
const ADMIN_DATABASE = '6f1d2c3b-0000-4000-8000-000000000013'
const ADMIN_SOURCE = '6f1d2c3b-0000-4000-8000-000000000014'
const ADMIN_ROW = '6f1d2c3b-0000-4000-8000-000000000015'
const ADMIN_PROPERTY = '6f1d2c3b-0000-4000-8000-000000000017'
const ADMIN_OPTION = '6f1d2c3b-0000-4000-8000-000000000018'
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
    { method: 'GET', path: `${MEMO}/files`, access: 'login', foreign: { path: `${MEMO}/files?pageId=${ADMIN_PAGE}`, status: 200 } },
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
    { method: 'POST', path: `${MEMO}/databases/:id/sources`, access: 'login', foreign: { path: `${MEMO}/databases/${ADMIN_DATABASE}/sources`, json: { title: '소스' } } },
    { method: 'PATCH', path: `${MEMO}/sources/:id`, access: 'login', foreign: { path: `${MEMO}/sources/${ADMIN_SOURCE}`, json: { title: '소스' } } },
    { method: 'DELETE', path: `${MEMO}/sources/:id`, access: 'login', foreign: { path: `${MEMO}/sources/${ADMIN_SOURCE}` } },
    { method: 'POST', path: `${MEMO}/sources/:id/move`, access: 'login', foreign: { path: `${MEMO}/sources/${ADMIN_SOURCE}/move`, json: { databaseId: ADMIN_DATABASE } } },
    { method: 'POST', path: `${MEMO}/sources/:id/restore`, access: 'login', foreign: { path: `${MEMO}/sources/${ADMIN_SOURCE}/restore` } },
    { method: 'POST', path: `${MEMO}/sources/:id/properties`, access: 'login', foreign: { path: `${MEMO}/sources/${ADMIN_SOURCE}/properties`, json: { name: '속성', type: 'text' } } },
    { method: 'PATCH', path: `${MEMO}/sources/:id/values`, access: 'login', foreign: { path: `${MEMO}/sources/${ADMIN_SOURCE}/values`, json: { rows: [{ pageId: ADMIN_ROW, values: { [ADMIN_PROPERTY]: null } }] } } },
    { method: 'PATCH', path: `${MEMO}/properties/:id`, access: 'login', foreign: { path: `${MEMO}/properties/${ADMIN_PROPERTY}`, json: { name: '속성' } } },
    { method: 'DELETE', path: `${MEMO}/properties/:id`, access: 'login', foreign: { path: `${MEMO}/properties/${ADMIN_PROPERTY}` } },
    { method: 'POST', path: `${MEMO}/properties/:id/type`, access: 'login', foreign: { path: `${MEMO}/properties/${ADMIN_PROPERTY}/type`, json: { type: 'text' } } },
    { method: 'PUT', path: `${MEMO}/properties/:id/type`, access: 'login', foreign: { path: `${MEMO}/properties/${ADMIN_PROPERTY}/type`, json: { type: 'text' } } },
    { method: 'POST', path: `${MEMO}/properties/:id/restore`, access: 'login', foreign: { path: `${MEMO}/properties/${ADMIN_PROPERTY}/restore` } },
    { method: 'POST', path: `${MEMO}/properties/:id/duplicate`, access: 'login', foreign: { path: `${MEMO}/properties/${ADMIN_PROPERTY}/duplicate`, json: {} } },
    { method: 'POST', path: `${MEMO}/properties/:id/options`, access: 'login', foreign: { path: `${MEMO}/properties/${ADMIN_PROPERTY}/options`, json: { name: '선택지' } } },
    { method: 'PATCH', path: `${MEMO}/options/:id`, access: 'login', foreign: { path: `${MEMO}/options/${ADMIN_OPTION}`, json: { name: '선택지' } } },
    { method: 'DELETE', path: `${MEMO}/options/:id`, access: 'login', foreign: { path: `${MEMO}/options/${ADMIN_OPTION}` } },
    { method: 'PATCH', path: `${MEMO}/pages/:id/values`, access: 'login', foreign: { path: `${MEMO}/pages/${ADMIN_ROW}/values`, json: { values: { [ADMIN_PROPERTY]: null } } } },
]
