import { expect } from 'playwright/test'
import type { Page } from '../browser'
import type { BrowserSuite, Stage } from '../scenario'
import { confirm, readDownload } from './actions'

const INBOX_ADDRESS = '/ko/mail'
const SETTINGS_ADDRESS = '/ko/mail/settings'
/** The account whose mailbox is on the mail server of the test. */
const IMAP_ACCOUNT = 'me@mail.test'
const GMAIL_ACCOUNT = 'me@gmail.test'
/** One folder of the pretended Gmail account always fails, so that the app has to show it. */
const FAILING_GMAIL_SYNC = /^502 POST \/api\/mail\/sync\/historical/
/** The app starts to select when a row is held. */
const LONG_PRESS_MS = 900
const ATTACHMENT = Buffer.from('첨부한 내용')

const list = (page: Page) => page.getByRole('main').getByRole('region').first()
const detail = (page: Page) => page.getByRole('region', { name: '메일 상세' })
const row = (page: Page, sender: string) =>
    list(page)
        .locator('[data-unread]')
        .filter({ has: page.getByRole('button', { name: new RegExp(`^${sender}, `) }) })
const account = (page: Page, address: string) => page.getByRole('navigation', { name: '주 메뉴' }).getByRole('region', { name: address })
const setting = (page: Page, address: string) => page.getByRole('listitem').filter({ hasText: address })

const openInbox = async ({ page, open }: Stage) => {
    await open(INBOX_ADDRESS)
    await expect(row(page, 'sender12')).toBeVisible()
    await page.waitForLoadState('networkidle')
}

const openMail = async (page: Page, sender: string, subject: string) => {
    await list(page)
        .getByRole('button', { name: new RegExp(`^${sender}, `) })
        .click()
    await expect(detail(page).getByRole('heading', { name: subject, level: 2 })).toBeVisible()
}

const addRecipient = async (page: Page, field: string, address: string) => {
    await page.getByRole('combobox', { name: field, exact: true }).fill(address)
    await page.keyboard.press('Enter')
}

const writeBody = async (page: Page, text: string) => {
    await page.locator('[contenteditable=true]').first().click()
    await page.keyboard.insertText(text)
}

const findStoredMail = async ({ readMails }: Stage, subject: string) => (await readMails()).find((mail) => mail.subject === subject)

export const mailSuite: BrowserSuite = {
    app: 'mail',
    scenarios: [
        {
            name: 'GitHub 로 로그인하고 로그아웃한다',
            run: async ({ page, open, gateway }) => {
                gateway.chooseAccounts({ github: 'link' })
                await open('/')
                await expect(page).toHaveURL(/\/login/)
                await page.getByRole('button', { name: 'GitHub로 로그인' }).click()
                await expect(page).toHaveURL(/\/mail$/)
                await expect(account(page, IMAP_ACCOUNT)).toBeVisible()
                await page.waitForLoadState('networkidle')
                await page.getByRole('button', { name: '사용자 메뉴' }).click()
                await page.getByRole('menuitem', { name: '로그아웃' }).click()
                await expect(page).toHaveURL(/\/login/)
                await open(INBOX_ADDRESS)
                await expect(page).toHaveURL(/\/login/)
            },
        },
        {
            name: '메일을 읽고 첨부를 내려받는다',
            actor: 'user',
            run: async (stage) => {
                const { page } = stage
                await openInbox(stage)
                await openMail(page, '홍길동', '제목')
                const body = detail(page).frameLocator('iframe')
                await expect(body.getByText('안녕하세요')).toBeVisible()
                await expect(body.locator('img')).toHaveAttribute('src', /^data:image\/png/)
                await expect(row(page, '홍길동')).toHaveAttribute('data-unread', 'false')
                await expect.poll(async () => (await findStoredMail(stage, '제목'))?.flags).toContain('\\Seen')
                const memo = detail(page).getByRole('listitem').filter({ hasText: '메모.txt' })
                const [downloaded] = await Promise.all([page.waitForEvent('download'), memo.getByRole('button', { name: '다운로드' }).click()])
                expect((await readDownload(downloaded)).length).toBeGreaterThan(0)
                expect(downloaded.suggestedFilename()).toBe('메모.txt')
            },
        },
        {
            name: '별표를 달고 안 읽음으로 돌린다',
            actor: 'user',
            run: async (stage) => {
                const { page } = stage
                await openInbox(stage)
                const mail = row(page, 'sender10')
                await mail.hover()
                await mail.getByRole('button', { name: '별표', exact: true }).last().click()
                await expect(mail.getByRole('button', { name: '별표 해제' }).first()).toBeVisible()
                await mail.getByRole('button', { name: '읽지 않음으로 표시' }).click()
                await expect(mail).toHaveAttribute('data-unread', 'true')
                await expect.poll(async () => (await findStoredMail(stage, 'Message 10'))?.flags).toEqual(['\\Flagged'])
                await account(page, IMAP_ACCOUNT).getByRole('button', { name: '중요 메일' }).click()
                await expect(list(page).getByRole('button', { name: /^sender10, / })).toBeVisible()
                await expect(list(page).getByRole('button', { name: /^sender9, / })).toHaveCount(0)
                const starred = row(page, 'sender10')
                await starred.hover()
                await starred.getByRole('button', { name: '별표 해제' }).last().click()
                await expect(starred).toHaveCount(0)
                await expect.poll(async () => (await findStoredMail(stage, 'Message 10'))?.flags).toEqual([])
            },
        },
        {
            name: '여러 메일을 골라 폴더로 옮기고 지운다',
            actor: 'user',
            run: async (stage) => {
                const { page } = stage
                await openInbox(stage)
                await row(page, 'sender8').click({ delay: LONG_PRESS_MS })
                await page.getByRole('checkbox', { name: 'sender6 메일 선택' }).click()
                await expect(page.getByText('2개 선택')).toBeVisible()
                await page.getByRole('button', { name: '폴더로 이동' }).click()
                await page.getByRole('menuitem', { name: '2026' }).click()
                await expect(row(page, 'sender8')).toHaveCount(0)
                await expect.poll(async () => (await findStoredMail(stage, 'Message 8'))?.folder).toBe('업무/2026')
                await account(page, IMAP_ACCOUNT).getByRole('button', { name: '2026' }).click()
                await expect(list(page).getByRole('button', { name: /^sender6, / })).toBeVisible()

                await account(page, IMAP_ACCOUNT)
                    .getByRole('button', { name: /^받은편지함/ })
                    .click()
                const mail = row(page, 'sender4')
                await mail.hover()
                await mail.getByRole('button', { name: '삭제' }).click()
                await expect(mail).toHaveCount(0)
                await expect.poll(async () => (await findStoredMail(stage, 'Message 4'))?.folder).not.toBe('INBOX')
            },
        },
        {
            name: '파일을 붙여 새 메일을 보낸다',
            actor: 'user',
            run: async (stage) => {
                const { page, takeOutgoing } = stage
                await openInbox(stage)
                await page.getByRole('button', { name: '새 메일', exact: true }).click()
                await addRecipient(page, '받는 사람', 'friend@example.test')
                await addRecipient(page, '참조', 'boss@example.test')
                await page.getByRole('textbox', { name: '제목' }).fill('브라우저에서 보낸 메일')
                await writeBody(page, '본문입니다')
                await page
                    .getByRole('dialog')
                    .locator('input[type=file]')
                    .last()
                    .setInputFiles({ name: '자료.pdf', mimeType: 'application/pdf', buffer: ATTACHMENT })
                await expect(page.getByRole('dialog').getByText('자료.pdf')).toBeVisible()
                await expect(page.getByRole('dialog').getByRole('button', { name: '보내기' })).toBeEnabled()
                takeOutgoing()
                await page.getByRole('dialog').getByRole('button', { name: '보내기' }).click()
                await expect(page.getByText('메일을 보냈습니다')).toBeVisible()
                const sent = takeOutgoing().find((request) => request.startsWith('SMTP '))
                expect(sent).toContain('브라우저에서 보낸 메일')
                expect(sent).toContain('friend@example.test')
                expect(sent).toContain('boss@example.test')
                expect(sent).toContain('자료.pdf')
                expect(sent).toContain('본문입니다')
            },
        },
        {
            name: '텍스트 파일을 붙였다가 뺀다',
            actor: 'user',
            fixed: '원본은 Bun 이 텍스트 형식 뒤에 붙이는 문자셋 때문에 텍스트 파일을 거절한다',
            run: async (stage) => {
                const { page, select } = stage
                await openInbox(stage)
                await page.getByRole('button', { name: '새 메일', exact: true }).click()
                const dialog = page.getByRole('dialog')
                await dialog.locator('input[type=file]').last().setInputFiles({ name: '메모장.txt', mimeType: 'text/plain', buffer: ATTACHMENT })
                await expect(dialog.getByText('메모장.txt')).toBeVisible()
                expect(await select("SELECT mime_type FROM cloud_assets WHERE original_name = '메모장.txt' AND purpose = 'mail'")).toEqual([{ mime_type: 'text/plain' }])
                await dialog.locator('[data-slot=attachment]').getByRole('button').click()
                await expect(dialog.getByText('메모장.txt')).toHaveCount(0)
                await expect.poll(() => select("SELECT id FROM cloud_assets WHERE original_name = '메모장.txt'")).toEqual([])
            },
        },
        {
            name: '답장하고 전달한다',
            actor: 'user',
            run: async (stage) => {
                const { page, takeOutgoing } = stage
                await openInbox(stage)
                await openMail(page, 'sender12', 'Message 12')
                await detail(page).getByRole('button', { name: '답장', exact: true }).last().click()
                await writeBody(page, '답장입니다')
                takeOutgoing()
                await detail(page).getByRole('button', { name: '답장', exact: true }).last().click()
                await expect(page.getByText('답장을 보냈습니다')).toBeVisible()
                const reply = takeOutgoing().find((request) => request.startsWith('SMTP '))
                expect(reply).toContain('sender12@example.test')
                expect(reply).toContain('server-12@example.test')
                expect(reply).toContain('답장입니다')

                await detail(page).getByRole('button', { name: '전달', exact: true }).last().click()
                await addRecipient(page, '받는 사람', 'friend@example.test')
                takeOutgoing()
                await detail(page).getByRole('button', { name: '전달', exact: true }).last().click()
                await expect(page.getByText('메일을 전달했습니다')).toBeVisible()
                expect(takeOutgoing().find((request) => request.startsWith('SMTP '))).toContain('friend@example.test')
            },
        },
        {
            name: '쓰던 메일을 저장했다가 이어 써서 보낸다',
            actor: 'user',
            allowed: [FAILING_GMAIL_SYNC],
            run: async (stage) => {
                const { page, select, takeOutgoing } = stage
                await openInbox(stage)
                await account(page, GMAIL_ACCOUNT).getByRole('button', { name: '임시보관함' }).click()
                await page.getByRole('button', { name: '새 메일', exact: true }).click()
                await page.getByRole('textbox', { name: '제목' }).fill('아직 쓰는 중')
                await writeBody(page, '초안입니다')
                await expect(page.getByRole('dialog').getByText('저장됨')).toBeVisible()
                await page.getByRole('dialog').getByRole('button', { name: '닫기' }).first().click()
                await expect(list(page).getByRole('button', { name: /아직 쓰는 중/ })).toBeVisible()
                expect(await select("SELECT is_draft FROM mail_messages WHERE subject = '아직 쓰는 중'")).toEqual([{ is_draft: 1 }])
                await list(page)
                    .getByRole('button', { name: /아직 쓰는 중/ })
                    .click()
                const editor = page.getByRole('dialog', { name: '임시보관 편집' })
                await expect(editor.getByRole('textbox', { name: '제목' })).toHaveValue('아직 쓰는 중')
                await editor.getByRole('textbox', { name: '제목' }).fill('다 쓴 메일')
                await expect.poll(() => select("SELECT is_draft FROM mail_messages WHERE subject = '다 쓴 메일'")).toEqual([{ is_draft: 1 }])
                await addRecipient(page, '받는 사람', 'friend@example.test')
                takeOutgoing()
                await editor.getByRole('button', { name: '보내기' }).click()
                await expect(page.getByText('메일을 보냈습니다')).toBeVisible()
                const sent = takeOutgoing().find((request) => request.includes('/messages/send'))
                expect(sent).toContain('다 쓴 메일')
                expect(sent).toContain('초안입니다')
                await expect.poll(() => select("SELECT id FROM mail_messages WHERE is_draft = 1 AND subject = '다 쓴 메일'")).toEqual([])
            },
        },
        {
            name: '조건을 걸어 찾는다',
            actor: 'user',
            run: async (stage) => {
                const { page } = stage
                await openInbox(stage)
                await page.getByRole('textbox', { name: '메일 검색...' }).fill('Message')
                await page.keyboard.press('Enter')
                await expect(page.getByText(/^결과 \d+건$/)).toBeVisible()
                await page.getByRole('toolbar', { name: '필터' }).getByRole('button', { name: '안읽음' }).click()
                await expect(page.getByRole('region', { name: '검색 결과' }).locator('[data-unread=false]')).toHaveCount(0)
                await expect(page.getByRole('region', { name: '검색 결과' }).locator('[data-unread=true]').first()).toBeVisible()
                await page.getByRole('textbox', { name: '메일 검색...' }).fill('from:hong@example.test')
                await page.keyboard.press('Enter')
                await expect(page.getByRole('region', { name: '검색 결과' }).getByRole('button', { name: /^홍길동, / })).toBeVisible()
            },
        },
        {
            name: '모두 읽음으로 바꾸고 다시 동기화한다',
            actor: 'user',
            run: async (stage) => {
                const { page, readMails } = stage
                await openInbox(stage)
                await account(page, IMAP_ACCOUNT).getByRole('button', { name: IMAP_ACCOUNT }).click({ button: 'right' })
                await page.getByRole('menuitem', { name: '모두 읽음 처리' }).click()
                await expect(list(page).locator('[data-unread=true]')).toHaveCount(0)
                await expect
                    .poll(async () => (await readMails()).filter(({ folder, flags }) => folder === 'INBOX' && !flags.includes('\\Seen')).length)
                    .toBe(0)
                await account(page, IMAP_ACCOUNT).getByRole('button', { name: '지금 동기화' }).click()
                await expect(account(page, IMAP_ACCOUNT).getByRole('button', { name: '지금 동기화' })).toBeEnabled()
            },
        },
        {
            name: 'AI 에게 메일을 묻고 대화를 관리한다',
            actor: 'user',
            run: async (stage) => {
                const { page, select, takeOutgoing } = stage
                await openInbox(stage)
                await openMail(page, 'sender11', 'Message 11')
                await page.getByRole('button', { name: 'AI 어시스턴트' }).click()
                const panel = page.getByRole('complementary', { name: 'AI 어시스턴트' })
                await panel.getByRole('button', { name: '모델 갱신' }).first().click()
                await panel.getByRole('button', { name: /^AI 제공자/ }).click()
                await page.getByRole('menuitemradio', { name: '내 클로드' }).click()
                await panel.getByRole('textbox', { name: '메일 내용에 대해 물어보세요' }).fill('이 메일은 무슨 내용이야?')
                takeOutgoing()
                await panel.getByRole('button', { name: '보내기' }).click()
                await expect(panel.getByText('안녕하세요 "따옴표"')).toBeVisible()
                const question = takeOutgoing().find((request) => request.includes('api.anthropic.com/v1/messages'))
                expect(question).toContain('이 메일은 무슨 내용이야?')
                expect(question).toContain('Body 11')
                await expect
                    .poll(async () =>
                        Number((await select("SELECT COUNT(*) AS count FROM ai_messages WHERE content LIKE '%이 메일은 무슨 내용이야?%'"))[0]?.count),
                    )
                    .toBe(1)

                await panel.getByRole('button', { name: '새 대화' }).click()
                await expect(panel.getByText('안녕하세요 "따옴표"')).toHaveCount(0)
                await panel.getByRole('button', { name: '대화 기록' }).click()
                await page.getByRole('listitem').filter({ hasText: '이 메일은 무슨 내용이야?' }).getByRole('button').first().click()
                await expect(panel.getByText('안녕하세요 "따옴표"')).toBeVisible()
                await panel.getByRole('button', { name: '대화 기록' }).click()
                const session = page.getByRole('listitem').filter({ hasText: '이 메일은 무슨 내용이야?' }).first()
                await session.getByRole('button', { name: '더 보기' }).click()
                await page.getByRole('menuitem', { name: '이름 변경' }).click()
                await page.getByRole('textbox', { name: '이름 변경' }).fill('바꾼 대화')
                await page.keyboard.press('Enter')
                const renamed = page.getByRole('listitem').filter({ hasText: '바꾼 대화' })
                await expect(renamed).toBeVisible()
                await renamed.getByRole('button', { name: '더 보기' }).click()
                await page.getByRole('menuitem', { name: '삭제' }).click()
                await confirm(page, '삭제')
                await expect(renamed).toHaveCount(0)
                await expect.poll(() => select("SELECT id FROM ai_sessions WHERE title = '바꾼 대화'")).toEqual([])
            },
        },
        {
            name: '안쪽 주소로는 계정을 추가할 수 없다',
            actor: 'user',
            allowed: [/^400 POST \/api\/mail\/accounts$/],
            run: async ({ page, open, select }) => {
                await open(SETTINGS_ADDRESS)
                await page.getByRole('button', { name: 'IMAP 계정 추가' }).click()
                const dialog = page.getByRole('dialog')
                await dialog.getByRole('textbox', { name: '아이디' }).fill('inside@mail.test')
                await dialog.getByRole('textbox', { name: '앱 비밀번호' }).fill('compare-password')
                await dialog.getByRole('textbox', { name: 'IMAP 호스트' }).fill('127.0.0.1')
                await dialog.getByRole('textbox', { name: 'SMTP 호스트' }).fill('127.0.0.1')
                await dialog.getByRole('button', { name: '계정 추가' }).click()
                await expect(page.getByText(/^실패: /)).toBeVisible()
                expect(await select("SELECT id FROM mail_accounts WHERE email = 'inside@mail.test'")).toEqual([])
            },
        },
        {
            name: 'Gmail 계정을 연결한다',
            actor: 'user',
            allowed: [FAILING_GMAIL_SYNC],
            run: async (stage) => {
                const { page, open, gateway, select } = stage
                gateway.chooseAccounts({ google: 'new' })
                await open(SETTINGS_ADDRESS)
                await page.getByRole('button', { name: 'Gmail 계정 추가' }).click()
                await expect(account(page, 'new+box@gmail.test')).toBeVisible()
                expect(await select("SELECT user_id, provider FROM mail_accounts WHERE email = 'new+box@gmail.test'")).toEqual([
                    { user_id: 'compare-user-normal', provider: 'gmail' },
                ])
            },
        },
        {
            name: '계정 이름과 서명을 바꾸고 순서를 옮기고 지운다',
            actor: 'user',
            run: async (stage) => {
                const { page, open, select } = stage
                await open(SETTINGS_ADDRESS)
                await setting(page, IMAP_ACCOUNT).getByRole('button', { name: '계정 수정' }).click()
                await page.getByRole('dialog').getByRole('textbox', { name: '표시 이름' }).fill('내 메일')
                await page.getByRole('dialog').getByRole('textbox', { name: '서명' }).fill('안녕히 계세요')
                await page.getByRole('dialog').getByRole('button', { name: '저장' }).click()
                await expect(page.getByText('계정이 수정되었습니다')).toBeVisible()
                expect(await select('SELECT display_name, signature FROM mail_accounts WHERE id = 2')).toEqual([
                    { display_name: '내 메일', signature: '안녕히 계세요' },
                ])
                await setting(page, IMAP_ACCOUNT).getByRole('button', { name: '연결 테스트' }).click()
                await expect(page.getByText('연결에 성공했습니다')).toBeVisible()
                await page.getByRole('button', { name: '내 메일 순서 변경' }).focus()
                await page.keyboard.press('ArrowDown')
                await expect
                    .poll(
                        async () =>
                            (await select('SELECT id FROM mail_accounts WHERE user_id = ? ORDER BY sort_order LIMIT 1', ['compare-user-normal']))[0]
                                ?.id,
                    )
                    .toBe(1)
                await setting(page, 'me@naver.test').getByRole('button', { name: '삭제' }).click()
                await confirm(page, '삭제')
                await expect(setting(page, 'me@naver.test')).toHaveCount(0)
                await expect.poll(() => select("SELECT id FROM mail_accounts WHERE email = 'me@naver.test'")).toEqual([])
            },
        },
    ],
}
