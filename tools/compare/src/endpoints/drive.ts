import type { HubEndpoint } from './types'

const ADMIN_FOLDER = 'compare-folder-admin'

/** Endpoints of the drive. */
export const DRIVE_ENDPOINTS: HubEndpoint[] = [
    {
        method: 'GET',
        path: '/api/drive/assets/:assetId/download-url',
        access: 'login',
        foreign: { path: '/api/drive/assets/6/download-url' },
    },
    { method: 'GET', path: '/api/drive/usage', access: 'login', foreign: { path: `/api/drive/usage?folderId=${ADMIN_FOLDER}` } },
    {
        method: 'POST',
        path: '/api/drive/items/delete',
        access: 'login',
        foreign: { path: '/api/drive/items/delete', json: { assetIds: [6], folderIds: [ADMIN_FOLDER] }, status: 200 },
    },
    {
        method: 'POST',
        path: '/api/drive/items/move',
        access: 'login',
        foreign: { path: '/api/drive/items/move', json: { assetIds: [6], folderIds: [ADMIN_FOLDER], targetFolderId: null }, status: 200 },
    },
    {
        method: 'POST',
        path: '/api/drive/items/visibility',
        access: 'login',
        foreign: { path: '/api/drive/items/visibility', json: { assetIds: [6], isPublic: true }, status: 200 },
    },
    // A ticket in the form proves that a file may be sent. Whoever sends none hears that it is missing.
    { method: 'POST', path: '/upload', access: 'public' },
    { method: 'GET', path: '/api/drive/lifecycle/clean-uploads', access: 'key' },
    { method: 'POST', path: '/api/drive/lifecycle/clean-uploads', access: 'key' },
    { method: 'GET', path: '/api/drive/admin/assets', access: ['admin'] },
    { method: 'DELETE', path: '/api/drive/admin/assets/:assetId', access: ['admin'] },
    { method: 'GET', path: '/api/drive/admin/folders', access: ['admin'] },
    { method: 'GET', path: '/api/drive/admin/lifecycle-logs', access: ['admin'] },
]
