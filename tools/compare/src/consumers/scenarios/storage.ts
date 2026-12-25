import { SESSION_ADDITIONS, type Scenario } from './types'

/** What the new hub adds to files, uploads and the quota. */
const DRIVE_ADDITIONS = /\.(?:kind|publicUrl|accessCount|limits|uploadUrl)$/
/** The new hub answers with the whole folder after it was made or changed. */
const FOLDER_ADDITIONS = /^폴더 (?:만들기|이름 바꾸기|옮기기)\.value\./

export const storageScenario: Scenario = {
    directory: 'gumyo.net/apps/storage',
    origin: 'https://box.gumyo.net',
    additions: [SESSION_ADDITIONS, DRIVE_ADDITIONS, FOLDER_ADDITIONS],
    run: async ({ signIn, load, step }) => {
        const [drive, download, upload, auth, authClient] = await Promise.all([
            load(
                'entities/drive/api.ts',
                'listFolders',
                'listAssets',
                'getFolderDetail',
                'createFolder',
                'updateFolder',
                'getAssetDetail',
                'updateAsset',
                'getQuota',
                'deleteAsset',
                'deleteFolder',
            ),
            load('entities/drive/download.ts', 'downloadAsset'),
            load('entities/drive/upload.ts', 'validateBeforeUpload', 'uploadFileWithProgress'),
            load('entities/auth/api.ts', 'getSession', 'signOut'),
            load('entities/auth/auth-client.ts', 'signIn', 'updateUser', 'signOut', 'authClient'),
        ])
        await step('비로그인 세션', () => auth.getSession())
        await step('비로그인 폴더', () => drive.listFolders())
        await step('비로그인 파일', () => drive.listAssets({ page: 1 }))
        await step('로그인 시작', () =>
            authClient.signIn.social({ provider: 'google', callbackURL: 'https://box.gumyo.net/storage', disableRedirect: true }),
        )

        signIn('user')
        await step('세션', () => auth.getSession())
        await step('이름 바꾸기', () => authClient.updateUser({ name: '새 이름' }))
        await step('바꾼 세션', () => auth.getSession())
        await step('폴더', () => drive.listFolders())
        await step('안쪽 폴더', () => drive.listFolders('compare-folder-docs'))
        await step('폴더 경로', () => drive.getFolderDetail('compare-folder-2026'))
        await step('남의 폴더', () => drive.getFolderDetail('compare-folder-admin'))
        const folder = await step('폴더 만들기', () => drive.createFolder({ name: '연동 폴더', parentId: 'compare-folder-docs' }))
        await step('같은 이름 폴더', () => drive.createFolder({ name: '연동 폴더', parentId: 'compare-folder-docs' }))
        await step('폴더 이름 바꾸기', () => drive.updateFolder(folder?.id, { name: '바꾼 폴더' }))
        await step('폴더 옮기기', () => drive.updateFolder(folder?.id, { parentId: null }))
        await step('자기 안으로 옮기기', () => drive.updateFolder('compare-folder-docs', { parentId: 'compare-folder-work' }))
        await step('파일', () => drive.listAssets())
        await step('파일 정렬', () => drive.listAssets({ page: 1, limit: 2, sort: 'name', order: 'asc' }))
        await step('폴더 안 파일', () => drive.listAssets({ folderId: 'compare-folder-photos', mimeType: 'image' }))
        await step('최상위 파일', () => drive.listAssets({ folderId: 'root', sort: 'size', order: 'desc' }))
        await step('파일 상세', () => drive.getAssetDetail(1))
        await step('공개 파일 상세', () => drive.getAssetDetail(2))
        await step('남의 파일', () => drive.getAssetDetail(6))
        await step('파일 이름 바꾸기', () => drive.updateAsset(1, { originalName: '새 이름.pdf', isPublic: true }))
        await step('파일 옮기기', () => drive.updateAsset(1, { folderId: folder?.id }))
        await step('파일 꺼내기', () => drive.updateAsset(1, { folderId: null }))
        await step('올리기 전 검사', () => ['a.exe', 'a.txt'].map((name) => upload.validateBeforeUpload(new File(['a'], name))))
        await step('파일 올리기', () => upload.uploadFileWithProgress(new File(['내용'], '연동.txt', { type: 'text/plain' }), null, () => undefined))
        await step('내려받기', () => download.downloadAsset(1))
        await step('없는 파일 내려받기', () => download.downloadAsset(999))
        await step('용량', () => drive.getQuota())
        await step('파일 지우기', () => drive.deleteAsset(1))
        await step('폴더 지우기', () => drive.deleteFolder(folder?.id))
        await step('없는 폴더 지우기', () => drive.deleteFolder('nothing'))
        await step('로그아웃', () => auth.signOut())
        await step('로그아웃 뒤 세션', () => auth.getSession())

        signIn('other')
        await step('브라우저 로그아웃', () => authClient.signOut())
        await step('브라우저 세션', () => authClient.authClient.getSession())
    },
}
