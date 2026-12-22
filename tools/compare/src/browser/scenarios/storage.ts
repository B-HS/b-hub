import { expect } from 'playwright/test'
import type { Locator, Page } from '../browser'
import type { BrowserSuite, Stage } from '../scenario'
import { confirm, readDownload } from './actions'
import { createPicture } from './files'

const PICTURE = { width: 320, height: 200 }
const DOCUMENT = Buffer.from('내려받을 자료')
const GRAB_OFFSET = 4
const DRAG_STEPS = 12
const FILE_INPUT = 'input[type=file]'
/** Next.js hides the reasons of failed server actions in production, so the app shows its general message. The original hub gives the same result. */
const HIDDEN_REASON = '오류가 발생했습니다.'
const FAILED_ACTION = /^500 POST storage\.gumyo\.net\/storage/
/** The app asks once more for the contents of a folder that it has just deleted. */
const REFRESHED_DELETED_FOLDER = /^404 GET \/api\/drive\/(folders\?parentId|assets\?folderId)=/

const grid = (page: Page) => page.getByRole('region', { name: '나의 스토리지' })
const card = (page: Page, name: string | RegExp) => grid(page).locator('[aria-roledescription=draggable]').and(page.getByRole('button', { name }))
const trail = (page: Page) => page.getByRole('navigation', { name: '현재 위치' })

/** The page is usable once its own requests are done. */
const openStorage = async ({ page, open }: Stage) => {
    await open('/storage')
    await expect(card(page, '문서')).toBeVisible()
    await page.waitForLoadState('networkidle')
}

const fillDialog = async (page: Page, label: string, value: string) => {
    await page.getByRole('dialog').getByLabel(label).fill(value)
    await page.getByRole('dialog').getByRole('button', { name: '저장' }).click()
}

const chooseFromCard = async (page: Page, name: string | RegExp, item: string) => {
    await card(page, name).click({ button: 'right' })
    await page.getByRole('menuitem', { name: item }).click()
}

/** The app looks at the outline of the dragged card, not at the pointer. The card is held at its top so that it starts at the target. */
const dragOnto = async (page: Page, dragged: Locator, target: Locator) => {
    const [from, to] = await Promise.all([dragged.boundingBox(), target.boundingBox()])
    if (!from || !to) throw new Error('끌 대상이 화면에 없습니다')
    await page.mouse.move(from.x + GRAB_OFFSET, from.y + GRAB_OFFSET)
    await page.mouse.down()
    await page.mouse.move(to.x + GRAB_OFFSET, to.y + GRAB_OFFSET - 1, { steps: DRAG_STEPS })
    await page.mouse.up()
}

const upload = (page: Page, name: string, mimeType: string, buffer: Buffer) =>
    page.locator(FILE_INPUT).first().setInputFiles({ name, mimeType, buffer })

const findAsset = async ({ select }: Stage, name: string) =>
    (
        await select(
            'SELECT id, folder_id, is_public, upload_status, storage_tiers, thumbnail_blob IS NOT NULL AS hasThumbnail FROM cloud_assets WHERE original_name = ?',
            [name],
        )
    )[0]

export const storageSuite: BrowserSuite = {
    app: 'storage',
    scenarios: [
        {
            name: '손님은 로그인 화면으로 간다',
            run: async ({ page, open }) => {
                await open('/')
                await expect(page.getByRole('heading', { level: 1 })).toBeVisible()
                await open('/storage')
                await expect(page).toHaveURL(/\/login/)
            },
        },
        {
            name: 'Google 로 로그인하고 로그아웃한다',
            run: async ({ page, open, gateway }) => {
                gateway.chooseAccounts({ google: 'google' })
                await open('/login')
                await page.getByRole('button', { name: 'Google' }).click()
                await expect(page).toHaveURL('https://storage.gumyo.net/storage')
                await expect(card(page, '관리자')).toBeVisible()
                await page.getByRole('button', { name: '계정 메뉴' }).click()
                await expect(page.getByText('admin@example.test')).toBeVisible()
                await page.getByRole('menuitem', { name: '로그아웃' }).click()
                await expect(page).not.toHaveURL(/\/storage$/)
                await open('/storage')
                await expect(page).toHaveURL(/\/login/)
            },
        },
        {
            name: '폴더를 만들고 들어가고 바꾸고 지운다',
            actor: 'user',
            allowed: [REFRESHED_DELETED_FOLDER, FAILED_ACTION],
            run: async (stage) => {
                const { page, select } = stage
                await openStorage(stage)
                await page.getByRole('button', { name: '새 폴더' }).first().click()
                await fillDialog(page, '폴더 이름', '브라우저 폴더')
                await expect(card(page, '브라우저 폴더')).toBeVisible()
                await card(page, '문서').dblclick()
                await expect(trail(page).getByText('문서')).toBeVisible()
                await card(page, '업무').dblclick()
                await expect(card(page, /video\.mp4/)).toBeVisible()
                await trail(page).getByText('홈').click()
                await expect(card(page, '브라우저 폴더')).toBeVisible()
                await chooseFromCard(page, '브라우저 폴더', '이름 변경')
                await fillDialog(page, '새 이름', '바꾼 폴더')
                await expect(card(page, '바꾼 폴더')).toBeVisible()
                expect(await select("SELECT user_id FROM drive_folders WHERE name = '바꾼 폴더'")).toEqual([{ user_id: 'compare-user-normal' }])
                await chooseFromCard(page, '바꾼 폴더', '삭제')
                await confirm(page, '삭제')
                await expect(card(page, '바꾼 폴더')).toHaveCount(0)
                await expect.poll(() => select("SELECT id FROM drive_folders WHERE name = '바꾼 폴더'")).toEqual([])
            },
        },
        {
            name: '같은 이름의 폴더는 거절된다',
            actor: 'user',
            allowed: [/^409 POST \/api\/drive\/folders /, FAILED_ACTION],
            run: async (stage) => {
                const { page } = stage
                await openStorage(stage)
                await page.getByRole('button', { name: '새 폴더' }).first().click()
                await fillDialog(page, '폴더 이름', '문서')
                await expect(page.getByText(HIDDEN_REASON).first()).toBeVisible()
            },
        },
        {
            name: '사진을 올리고 보고 내려받고 지운다',
            actor: 'user',
            allowed: [/^409 POST \/api\/drive\/assets\/prepare/],
            run: async (stage) => {
                const { page, takeOutgoing } = stage
                const picture = createPicture(PICTURE.width, PICTURE.height)
                await openStorage(stage)
                await upload(page, '새 사진.png', 'image/png', picture)
                await expect(card(page, /새 사진\.png/)).toBeVisible()
                await expect
                    .poll(async () => await findAsset(stage, '새 사진.png'))
                    .toMatchObject({ upload_status: 'ready', storage_tiers: 'L1', hasThumbnail: 1 })
                await expect(card(page, /새 사진\.png \d+ B/)).toBeVisible()

                await card(page, /새 사진\.png/).click()
                const detail = page.getByRole('complementary', { name: '상세 정보' })
                const preview = detail.getByRole('img', { name: '새 사진.png' })
                await expect.poll(() => preview.evaluate((image) => ('naturalWidth' in image ? image.naturalWidth : 0))).toBe(PICTURE.width)
                await detail.getByRole('switch', { name: '공개 전환' }).click()
                await expect(detail.getByText('공개', { exact: true })).toBeVisible()
                await expect.poll(async () => (await findAsset(stage, '새 사진.png'))?.is_public).toBe(1)

                await upload(page, '새 사진.png', 'image/png', picture)
                await expect(page.getByText('이미 업로드된 파일입니다.').first()).toBeVisible()

                await upload(page, '자료.bin', 'application/octet-stream', DOCUMENT)
                await expect(card(page, /자료\.bin \d+ B/)).toBeVisible()
                const [downloaded] = await Promise.all([page.waitForEvent('download'), chooseFromCard(page, /자료\.bin/, '다운로드')])
                expect((await readDownload(downloaded)).equals(DOCUMENT)).toBe(true)

                takeOutgoing()
                await chooseFromCard(page, /새 사진\.png/, '삭제')
                await confirm(page, '삭제')
                await expect(card(page, /새 사진\.png/)).toHaveCount(0)
                await expect.poll(() => findAsset(stage, '새 사진.png')).toBeUndefined()
                expect(takeOutgoing().some((request) => request.startsWith('DELETE /r2/compare-bucket/users/compare-user-normal/'))).toBe(true)
            },
        },
        {
            name: '파일 이름을 바꾸고 폴더로 끌어 옮긴다',
            actor: 'user',
            run: async (stage) => {
                const { page } = stage
                await openStorage(stage)
                await chooseFromCard(page, /lost\.txt/, '이름 변경')
                await fillDialog(page, '새 이름', 'found.txt')
                await expect(card(page, /found\.txt/)).toBeVisible()
                await dragOnto(
                    page,
                    card(page, /found\.txt/),
                    page.getByRole('complementary', { name: '폴더' }).getByRole('button', { name: '문서' }),
                )
                await expect(card(page, /found\.txt/)).toHaveCount(0)
                expect(await findAsset(stage, 'found.txt')).toMatchObject({ folder_id: 'compare-folder-docs' })
            },
        },
        {
            name: '정렬하고 걸러 본다',
            actor: 'user',
            run: async (stage) => {
                const { page, gateway } = stage
                await openStorage(stage)
                await card(page, 'Photos').dblclick()
                await expect(card(page, /photo\.png/)).toBeVisible()
                await page.getByRole('radio', { name: '목록 보기' }).click()
                await expect(grid(page).getByText('photo.png')).toBeVisible()
                await page.getByRole('button', { name: '필터' }).click()
                await page.getByRole('menuitemradio', { name: '비디오' }).click()
                await expect(grid(page).getByText('photo.png')).toHaveCount(0)
                await expect.poll(() => gateway.hasAnswered(/^200 GET .*mimeType=video/)).toBe(true)
            },
        },
        {
            name: '남은 공간보다 큰 파일은 거절된다',
            actor: 'user',
            allowed: [/^4\d\d POST \/api\/drive\/assets\/prepare/],
            run: async (stage) => {
                const { page } = stage
                await openStorage(stage)
                await upload(page, 'big.bin', 'application/octet-stream', Buffer.alloc(20_000, 1))
                await expect(page.getByText('저장 공간이 부족합니다.').first()).toBeVisible()
            },
        },
        {
            name: '이름을 바꾼다',
            actor: 'user',
            run: async ({ page, open, select }) => {
                await open('/mypage')
                await page.getByLabel('이름', { exact: true }).fill('바꾼 이름')
                await page.getByRole('button', { name: '저장' }).click()
                await expect(page.getByText('이름이 변경되었습니다.')).toBeVisible()
                await expect(page.getByRole('heading', { name: '바꾼 이름' })).toBeVisible()
                expect(await select("SELECT name FROM user WHERE id = 'compare-user-normal'")).toEqual([{ name: '바꾼 이름' }])
            },
        },
    ],
}
