import { expect } from 'playwright/test'
import type { Page } from '../browser'
import type { BrowserSuite, Stage } from '../scenario'
import { chooseFromMenu, confirm } from './actions'
import { createPicture } from './files'

const PICTURE = { width: 640, height: 360 }
/** Next.js answers some of its own prefetches with 404 while it renews a page. The same happens in front of the original hub. */
const PREFETCH = /^404 GET blog\.gumyo\.net\/article\/\d+\?_rsc=/
const FEEDS = ['/feed.xml', '/sitemap.xml', '/llms.txt', '/robots.txt', '/og/site', '/md/article/1']

const readFile = (page: Page, path: string) =>
    page.evaluate(async (address) => {
        const response = await fetch(address)
        return { status: response.status, text: await response.text() }
    }, path)

const comment = (page: Page, text: string) => page.getByRole('list', { name: '댓글' }).getByRole('listitem').filter({ hasText: text })

const chooseOrCreate = async (page: Page, field: string, value: string) => {
    await page.getByRole('combobox', { name: field, exact: true }).click()
    await page.getByRole('combobox', { name: `${field} 검색` }).fill(value)
    await page.getByRole('option').filter({ hasText: value }).first().click()
}

const writePost = async (page: Page, title: string, body: string) => {
    await page.getByRole('textbox', { name: '제목' }).fill(title)
    await page.getByRole('textbox', { name: '본문' }).click()
    await page.keyboard.insertText(body)
    await page.getByRole('tab', { name: '설정' }).click()
}

const findPost = async ({ select }: Stage, title: string) => {
    const [post] = await select('SELECT * FROM posts WHERE title = ?', [title])
    if (!post) throw new Error(`저장된 글이 없습니다: ${title}`)
    return post
}

const openPostMenu = (page: Page, item: string) => chooseFromMenu(page, page.getByRole('button', { name: '글 관리 더보기' }), item)

export const bblogSuite: BrowserSuite = {
    app: 'bblog',
    scenarios: [
        {
            name: '손님이 글을 찾아 읽는다',
            run: async ({ page, open }) => {
                await open('/')
                await expect(page.getByRole('list', { name: '최근 글' }).getByRole('link', { name: /첫 글/ })).toBeVisible()
                await page.getByRole('navigation', { name: '사이트 메뉴' }).getByRole('link', { name: '글' }).click()
                await expect(page).toHaveURL(/\/article$/)
                await page.getByRole('textbox', { name: '글 검색어' }).first().fill('첫 글')
                await page.keyboard.press('Enter')
                await expect(page).toHaveURL(/keyword=/)
                await page.getByRole('main').locator('a[href="/article/1"]').first().click()
                await expect(page).toHaveURL(/\/article\/1$/)
                await expect(page.getByRole('heading', { name: '첫 글', level: 1 })).toBeVisible()
                await expect(page.getByRole('article').getByText('강조')).toBeVisible()
                await expect(comment(page, '비밀글입니다.')).toBeVisible()
                await expect(comment(page, '좋은 글이네요')).toBeVisible()
                await open('/article?categoryId=2')
                await expect(page.getByRole('main').getByText('100% 완성_글').first()).toBeVisible()
                await expect(page.getByRole('main').getByText('첫 글')).toHaveCount(0)
                await open('/article?tagIds=1,2')
                await expect(page.getByRole('main').getByText('첫 글').first()).toBeVisible()
            },
        },
        {
            name: '숨긴 글과 관리 화면은 손님에게 열리지 않는다',
            allowed: [/^404 GET blog\.gumyo\.net\/(article\/3|settings|write|edit\/1)/, /^404 GET \/api\/blog\/(posts\/3|comments\?postId=3) /],
            run: async ({ page, open }) => {
                await open('/article/3')
                await expect(page.getByText('숨긴 본문')).toHaveCount(0)
                for (const path of ['/settings', '/write', '/edit/1']) {
                    await open(path)
                    await expect(page.getByRole('textbox', { name: /제목|이름/ })).toHaveCount(0)
                }
            },
        },
        {
            name: '검색 엔진용 파일이 만들어진다',
            run: async ({ page, open }) => {
                await open('/')
                const files = await Promise.all(FEEDS.map((path) => readFile(page, path)))
                expect(files.map(({ status }) => status)).toEqual(FEEDS.map(() => 200))
                expect(files[0]?.text).toContain('첫 글')
                expect(files[1]?.text).toContain('/article/1')
                expect(files[5]?.text).toContain('안녕하세요')
            },
        },
        {
            name: 'GitHub 로 로그인하고 로그아웃한다',
            run: async ({ page, open, gateway, select }) => {
                gateway.chooseAccounts({ github: 'link' })
                await open('/login?next=/article/1')
                await page.getByRole('button', { name: 'GitHub로 계속하기' }).click()
                await expect(page).toHaveURL(/blog\.gumyo\.net\/article\/1$/)
                await expect(page.getByRole('button', { name: '계정 메뉴, 일반 사용자' })).toBeVisible()
                const count = async () => (await select("SELECT COUNT(*) AS count FROM session WHERE user_id = 'compare-user-normal'"))[0]?.count
                const before = Number(await count())
                await page.getByRole('button', { name: '계정 메뉴, 일반 사용자' }).click()
                await page.getByRole('menuitem', { name: '로그아웃' }).click()
                await expect(page.getByRole('link', { name: '로그인' }).first()).toBeVisible()
                await expect.poll(async () => Number(await count())).toBe(before - 1)
            },
        },
        {
            name: '댓글을 쓰고 고치고 지운다',
            actor: 'user',
            allowed: [PREFETCH],
            run: async ({ page, open, openAs, select }) => {
                await open('/article/1')
                await page.getByRole('textbox', { name: '댓글' }).fill('브라우저에서 쓴 댓글')
                await page.getByRole('button', { name: '등록' }).click()
                await expect(comment(page, '브라우저에서 쓴 댓글')).toBeVisible()
                await comment(page, '브라우저에서 쓴 댓글').getByRole('button', { name: '댓글 수정' }).click()
                const editor = page.getByRole('list', { name: '댓글' }).getByRole('textbox')
                await editor.fill('고친 비밀 이야기')
                await page.getByRole('list', { name: '댓글' }).getByRole('checkbox', { name: '비밀 댓글' }).check()
                await page.getByRole('list', { name: '댓글' }).getByRole('button', { name: '수정', exact: true }).click()
                await expect(comment(page, '고친 비밀 이야기').getByText('비밀', { exact: true })).toBeVisible()
                expect(await select("SELECT isHide, userId FROM comments WHERE comment = '고친 비밀 이야기'")).toEqual([
                    { isHide: 1, userId: 'compare-user-normal' },
                ])
                const guest = await openAs(undefined, '/article/1')
                await expect(comment(guest, '비밀글입니다.').first()).toBeVisible()
                await expect(guest.getByText('고친 비밀 이야기')).toHaveCount(0)
                await comment(page, '고친 비밀 이야기').getByRole('button', { name: '댓글 삭제' }).click()
                await confirm(page, '삭제')
                await expect(comment(page, '고친 비밀 이야기')).toHaveCount(0)
                await expect.poll(() => select("SELECT commentId FROM comments WHERE comment = '고친 비밀 이야기'")).toEqual([])
                await open('/article/2')
                await expect(page.getByRole('heading', { name: '공지', level: 1 })).toBeVisible()
            },
        },
        {
            name: '관리자가 남의 댓글을 숨기고 지운다',
            actor: 'admin',
            allowed: [PREFETCH],
            run: async ({ page, open, select }) => {
                await open('/article/1')
                const manage = comment(page, '좋은 글이네요').getByRole('button', { name: /댓글 관리/ })
                await chooseFromMenu(page, manage, '비밀로 전환')
                await expect(comment(page, '좋은 글이네요').getByText('비밀', { exact: true })).toBeVisible()
                await chooseFromMenu(page, manage, '삭제')
                await confirm(page, '삭제')
                await expect(comment(page, '좋은 글이네요')).toHaveCount(0)
                await expect.poll(() => select('SELECT commentId FROM comments WHERE commentId = 1')).toEqual([])
            },
        },
        {
            name: '글을 발행하고 고치고 지운다',
            actor: 'admin',
            allowed: [/^404 GET blog\.gumyo\.net\/article\/\d+/, /^404 GET \/api\/blog\/(posts\/\d+|comments\?postId=\d+) /],
            run: async (stage) => {
                const { page, open, openAs, select } = stage
                await open('/write')
                await writePost(page, '브라우저에서 쓴 글', '## 소제목\n\n본문 **굵게** 입니다.\n')
                await chooseOrCreate(page, '카테고리', '새 분류')
                await chooseOrCreate(page, '태그', 'rust')
                await page.keyboard.press('Escape')
                await chooseOrCreate(page, '태그', '새 태그')
                await page.keyboard.press('Escape')
                await expect(page.getByRole('list', { name: '선택한 태그' }).getByRole('listitem')).toHaveCount(2)
                await page.getByLabel('올릴 이미지 선택').setInputFiles({
                    name: '사진.png',
                    mimeType: 'image/png',
                    buffer: createPicture(PICTURE.width, PICTURE.height),
                })
                await expect(page.getByText('업로드 완료')).toBeVisible()
                await page.getByRole('list', { name: '올린 이미지' }).getByRole('button').first().click()
                await page.getByRole('menuitem', { name: '본문에 넣기' }).click()
                await page.getByRole('button', { name: '발행', exact: true }).click()
                await expect
                    .poll(async () => (await select("SELECT isPublished FROM posts WHERE title = '브라우저에서 쓴 글'"))[0]?.isPublished)
                    .toBe(1)
                const { postId } = await findPost(stage, '브라우저에서 쓴 글')
                const reader = await openAs(undefined, `/article/${postId}`)
                await expect(reader.getByRole('heading', { name: '브라우저에서 쓴 글', level: 1 })).toBeVisible()
                await expect(reader.getByRole('main').getByRole('link', { name: '#새 태그' }).first()).toBeVisible()
                const picture = reader.getByRole('article').locator('img').first()
                await picture.scrollIntoViewIfNeeded()
                await expect
                    .poll(() =>
                        picture.evaluate((image) =>
                            'naturalWidth' in image && 'naturalHeight' in image ? Number(image.naturalWidth) / Number(image.naturalHeight) : 0,
                        ),
                    )
                    .toBeCloseTo(PICTURE.width / PICTURE.height, 1)

                await open(`/edit/${postId}`)
                await page.getByRole('textbox', { name: '제목' }).fill('고친 제목')
                await page.getByRole('button', { name: '변경 발행' }).click()
                await expect.poll(async () => (await select('SELECT title FROM posts WHERE postId = ?', [postId]))[0]?.title).toBe('고친 제목')
                await reader.reload()
                await expect(reader.getByRole('heading', { name: '고친 제목', level: 1 })).toBeVisible()

                await open(`/article/${postId}`)
                await openPostMenu(page, '공지로 고정')
                await expect(page.getByText('포스트가 수정되었습니다').first()).toBeVisible()
                await openPostMenu(page, '댓글 닫기')
                await expect
                    .poll(async () => (await select('SELECT isNotice, isComment FROM posts WHERE postId = ?', [postId]))[0])
                    .toEqual({ isNotice: 1, isComment: 0 })
                await openPostMenu(page, '삭제')
                await confirm(page, '삭제')
                await expect(page).toHaveURL(/\/article$/)
                await expect.poll(() => select('SELECT postId FROM posts WHERE postId = ?', [postId])).toEqual([])
                await reader.reload()
                await expect(reader.getByRole('heading', { name: '고친 제목', level: 1 })).toHaveCount(0)
            },
        },
        {
            name: '초안을 저장하고 예약하고 되돌린다',
            actor: 'admin',
            run: async (stage) => {
                const { page, open, select } = stage
                await open('/write')
                await writePost(page, '예약할 글', '예약 본문')
                await chooseOrCreate(page, '카테고리', '개발')
                await page.getByRole('button', { name: '초안 저장' }).click()
                await expect(page).toHaveURL(/\/edit\/\d+/)
                const { postId } = await findPost(stage, '예약할 글')
                await page.getByRole('tab', { name: '설정' }).click()
                await page.getByRole('radio', { name: '예약' }).click()
                await page.getByRole('button', { name: '예약 발행' }).click()
                const readStatus = async () =>
                    (await select('SELECT isPublished, published_at > NOW() AS isFuture FROM posts WHERE postId = ?', [postId]))[0]
                await expect.poll(readStatus).toEqual({ isPublished: 1, isFuture: 1 })
                await open('/article?status=scheduled')
                await expect(page.getByRole('main').getByText('예약할 글').first()).toBeVisible()
                await open(`/edit/${postId}`)
                await page.getByRole('tab', { name: '설정' }).click()
                await page.getByRole('button', { name: '예약 취소' }).click()
                await confirm(page, '예약 취소')
                await expect.poll(async () => (await readStatus())?.isPublished).toBe(0)
                await open('/article?status=draft')
                await expect(page.getByRole('main').getByText('예약할 글').first()).toBeVisible()
            },
        },
        {
            name: '공개 글의 작업본을 저장하고 버린다',
            actor: 'admin',
            run: async ({ page, open, openAs, select }) => {
                const count = async () => Number((await select('SELECT COUNT(*) AS count FROM post_drafts WHERE post_id = 7'))[0]?.count)
                await open('/edit/7')
                await page.getByRole('textbox', { name: '제목' }).fill('작업 중인 제목')
                await expect(page.getByText(/^작업본 저장됨/).first()).toBeVisible()
                expect(await count()).toBe(1)
                const reader = await openAs(undefined, '/article/7')
                await expect(reader.getByRole('heading', { name: '지울 글', level: 1 })).toBeVisible()
                await open('/article?status=revising')
                await expect(page.getByRole('main').locator('a[href*="/7"]').first()).toBeVisible()
                await open('/edit/7')
                await expect(page.getByRole('textbox', { name: '제목' })).toHaveValue('작업 중인 제목')
                await page.getByRole('tab', { name: '설정' }).click()
                await page.getByRole('button', { name: '작업본 버리기' }).click()
                await confirm(page, '작업본 버리기')
                await expect(page.getByRole('textbox', { name: '제목' })).toHaveValue('지울 글')
                expect(await count()).toBe(0)
            },
        },
        {
            name: '사진이 있는 로그를 남기고 지운다',
            actor: 'admin',
            run: async ({ page, open, openAs, select }) => {
                await open('/log')
                await page.getByRole('textbox', { name: '메시지 작성' }).fill('브라우저에서 쓴 로그')
                await page
                    .locator('[data-slot=log-attach-input]')
                    .setInputFiles({ name: 'log.png', mimeType: 'image/png', buffer: createPicture(300, 300) })
                await expect(page.getByRole('list', { name: '첨부한 이미지' }).getByRole('listitem')).toHaveCount(1)
                await page.getByRole('button', { name: '게시' }).click()
                const entry = page.locator('[data-slot=log-entry]').filter({ hasText: '브라우저에서 쓴 로그' })
                await expect(entry).toBeVisible()
                await expect(entry.getByRole('list', { name: '첨부 이미지' })).toBeVisible()
                const guest = await openAs(undefined, '/log')
                await expect(guest.getByText('브라우저에서 쓴 로그')).toBeVisible()
                await entry.getByRole('button', { name: '메시지 삭제' }).click()
                await confirm(page, '삭제')
                await expect(entry).toHaveCount(0)
                await expect.poll(() => select("SELECT id FROM messages WHERE body = '브라우저에서 쓴 로그' AND deleted_at IS NULL")).toEqual([])
            },
        },
        {
            name: '사이트 설정을 바꾸면 홈에 보인다',
            actor: 'admin',
            run: async ({ page, open, openAs }) => {
                await open('/settings')
                await page.getByRole('textbox', { name: '한 줄 소개' }).fill('바꾼 소개')
                await page.getByRole('button', { name: '도구 링크 추가' }).click()
                await page.getByRole('textbox', { name: '도구 4번 이름' }).fill('새 도구')
                await page.getByRole('textbox', { name: '도구 4번 주소' }).fill('https://new.gumyo.net')
                await page.getByRole('button', { name: '소개 2번 삭제' }).click()
                await page.getByRole('button', { name: '저장', exact: true }).click()
                await expect(page.getByRole('button', { name: '저장', exact: true })).toBeDisabled()
                const guest = await openAs(undefined, '/')
                await expect(guest.getByText('바꾼 소개')).toBeVisible()
                await expect(guest.getByRole('link', { name: /새 도구/ })).toBeVisible()
                await expect(guest.getByRole('link', { name: /깃허브/ })).toHaveCount(0)
            },
        },
        {
            name: '올린 이미지를 지운다',
            actor: 'admin',
            run: async ({ page, open, select }) => {
                const count = async () => Number((await select('SELECT COUNT(*) AS count FROM image_assets'))[0]?.count)
                await open('/write')
                await page.getByRole('tab', { name: '설정' }).click()
                const before = await count()
                await page.getByRole('list', { name: '올린 이미지' }).getByRole('button').first().click()
                await page.getByRole('menuitem', { name: '삭제' }).click()
                await confirm(page, '삭제')
                await expect.poll(count).toBe(before - 1)
            },
        },
    ],
}
