import { describe, expect, test } from 'bun:test'
import { MAIL_UPSTREAM } from '../cases/mail'
import { createCsrfToken } from '../page-requests'
import { useImapServer } from './imap-server'
import { createCalls } from './mail-calls'
import { useHub, type Hub } from './server'

const MESSAGES = '/api/mail/messages'
const SERVER = 2
/** The folders of the account with a server of its own. */
const INBOX = 7
const OTHER = 8
const TRASH = 9
const FAILURE = { status: 500, body: '{}' }

type Outcome = { updated?: boolean; deleted?: boolean; updatedIds: number[]; remoteFailedIds: number[] }

/** Fetches what the mail server has and returns the numbers of the messages in the inbox by their number there. */
const synchronize = async (getHub: () => Hub) => {
    const { status } = await createCalls(getHub).post('/api/mail/sync', { accountId: SERVER })
    expect(status).toBe(200)
    const rows: { id: number; folder_id: number; uid: number }[] = await getHub().sql`SELECT id, folder_id, uid FROM mail_messages`
    const ids = new Map(rows.map(({ id, folder_id: folder, uid }) => [`${folder}:${uid}`, id]))
    return (uid: number, folderId = INBOX) => ids.get(`${folderId}:${uid}`) ?? 0
}
/** Submits a form of the old pages and tells what the page will say. */
const submit = async (getHub: () => Hub, path: string, fields: Record<string, string>) => {
    const { headers } = await getHub().request(`/manage/mail/messages/${path}`, {
        method: 'POST',
        actor: 'user',
        headers: { 'content-type': 'application/x-www-form-urlencoded' },
        body: new URLSearchParams({ _csrf: createCsrfToken('user'), ...fields }).toString(),
    })
    return headers.get('location')
}
const readFolders = async (getHub: () => Hub, ids: number[]) => {
    const rows: { id: number; folder_id: number }[] = await getHub().sql`SELECT id, folder_id FROM mail_messages`
    const folders = new Map(rows.map(({ id, folder_id: folder }) => [id, folder]))
    return ids.map((id) => folders.get(id))
}

describe('지메일의 여러 건', () => {
    const getHub = useHub({
        upstream: [{ match: /\/messages\/m1\/trash/, ...FAILURE }, { match: /\/messages\/m2\/trash/, status: 404, body: '{}' }, ...MAIL_UPSTREAM],
    })
    const { post } = createCalls(getHub)

    test('바꾼 것과 실패한 것을 알리고, 남의 메일은 어느 쪽에도 없다', async () => {
        expect(await post<Outcome>(`${MESSAGES}/star`, { messageIds: [2, 1, 7] })).toMatchObject({
            status: 200,
            data: { updated: true, updatedIds: [1, 2], remoteFailedIds: [] },
        })
        expect(await post(`${MESSAGES}/star`, { messageIds: [7] })).toMatchObject({ status: 404, code: 'MAIL_MESSAGE_NOT_FOUND' })
        for (const messageIds of [[], [0], Array.from({ length: 101 }, (_, index) => index + 1)])
            expect((await post(`${MESSAGES}/star`, { messageIds })).status).toBe(400)
    })

    test('서버가 거절한 메일은 남기고, 이미 없는 메일과 나머지는 지운다', async () => {
        const deleted = await post<Outcome>(`${MESSAGES}/delete`, { messageIds: [1, 2, 4, 7] })
        expect(deleted).toMatchObject({ status: 200, data: { deleted: true, updatedIds: [2, 4], remoteFailedIds: [1] } })
        expect(await readFolders(getHub, [1, 2, 4, 7])).toEqual([1, undefined, undefined, 6])
        const [folder]: { message_count: number }[] = await getHub().sql`SELECT message_count FROM mail_folders WHERE id = 1`
        expect(folder?.message_count).toBe(1)
    })

    test('hub 에만 있는 초안은 메일 서버에 묻지 않는다', async () => {
        getHub().takeUpstreamRequests()
        for (const [action, extra] of [
            ['mark-unread', {}],
            ['move', { targetFolderId: 4 }],
            ['delete', {}],
        ] as const)
            expect((await post<Outcome>(`${MESSAGES}/${action}`, { messageIds: [6], ...extra })).data).toMatchObject({
                updatedIds: [6],
                remoteFailedIds: [],
            })
        expect(getHub().takeUpstreamRequests()).toEqual([])
        expect(await readFolders(getHub, [6])).toEqual([undefined])
    })
})

describe('지메일이 응답하지 않을 때', () => {
    const getHub = useHub({ upstream: [{ match: /batchModify|trash/, status: 403, body: '{}' }, ...MAIL_UPSTREAM] })
    const { post } = createCalls(getHub)

    test('표시와 이동은 hub 에 남고, 삭제는 하지 않는다', async () => {
        const failed = { updatedIds: [1, 2], remoteFailedIds: [1, 2] }
        for (const action of ['mark-read', 'mark-unread', 'star', 'unstar'])
            expect((await post<Outcome>(`${MESSAGES}/${action}`, { messageIds: [1, 2] })).data).toEqual({ updated: true, ...failed })
        const moved = await post<Outcome>(`${MESSAGES}/move`, { messageIds: [1, 2], targetFolderId: 4 })
        expect(moved.data).toEqual({ updated: true, ...failed })
        expect(await readFolders(getHub, [1, 2])).toEqual([4, 4])
        const before = await getHub().readTables()
        const deleted = await post<Outcome>(`${MESSAGES}/delete`, { messageIds: [1, 2] })
        expect(deleted).toMatchObject({ status: 200, data: { deleted: true, updatedIds: [], remoteFailedIds: [1, 2] } })
        expect(await getHub().readTables()).toEqual(before)
    })

    test('옛 화면은 지우지 못한 메일을 성공으로 알리지 않는다', async () => {
        const failed = '/manage/mail/messages?flash=err&code=unknown'
        expect(await submit(getHub, 'delete', { messageId: '1' })).toBe(failed)
        expect(await readFolders(getHub, [1])).toEqual([4])
        expect(await submit(getHub, 'move', { messageId: '1', targetFolderId: '1' })).toBe('/manage/mail/messages?flash=ok')
        expect(await submit(getHub, 'delete', { messageId: '6' })).toBe('/manage/mail/messages?flash=ok')
    })

    test('권한이 없다는 답을 받으면 나머지 메일은 묻지 않는다', async () => {
        const COUNT = 60
        const { sql, takeUpstreamRequests } = getHub()
        await sql`
            INSERT INTO mail_messages (id, account_id, folder_id, remote_message_id)
            SELECT 100 + number, 1, 1, CONCAT('many', number)
            FROM JSON_TABLE(${JSON.stringify(Array.from({ length: COUNT }, (_, index) => index + 1))}, '$[*]' COLUMNS (number INT PATH '$')) numbers`
        const messageIds = Array.from({ length: COUNT }, (_, index) => index + 101)
        takeUpstreamRequests()
        expect((await post<Outcome>(`${MESSAGES}/delete`, { messageIds })).data).toEqual({
            deleted: true,
            updatedIds: [],
            remoteFailedIds: messageIds,
        })
        const requests = takeUpstreamRequests().filter((line) => line.includes('/trash'))
        expect(requests.length).toBeGreaterThan(0)
        expect(requests.length).toBeLessThan(COUNT / 2)
        await sql`DELETE FROM mail_messages WHERE id > 100`
    })

    test('자격증명이 없는 계정의 메일도 남긴다', async () => {
        await getHub().sql`UPDATE mail_accounts SET better_auth_account_id = NULL WHERE id = 1`
        const deleted = await post<Outcome>(`${MESSAGES}/delete`, { messageIds: [3] })
        expect(deleted.data).toEqual({ deleted: true, updatedIds: [], remoteFailedIds: [3] })
        expect(await readFolders(getHub, [3])).toEqual([2])
    })
})

describe('메일 서버의 여러 건', () => {
    const getHub = useHub({ upstream: MAIL_UPSTREAM })
    const getServer = useImapServer(getHub, { INBOX: 9, Trash: 1, Sent: 4 })
    const { post } = createCalls(getHub)
    const remove = async (messageIds: number[]) => (await post<Outcome>(`${MESSAGES}/delete`, { messageIds })).data

    test('계정이 다른 메일을 함께 지운다', async () => {
        const idOf = await synchronize(getHub)
        const ids = [3, idOf(1), idOf(2)]
        expect(await remove(ids)).toEqual({ deleted: true, updatedIds: ids, remoteFailedIds: [] })
        expect(getServer().list('INBOX')).toEqual([3, 4, 5, 6, 7, 8, 9])
        expect(await readFolders(getHub, ids)).toEqual([undefined, undefined, undefined])
    })

    test.each(['UID STORE', 'UID EXPUNGE', 'SELECT', 'LOGIN'])('서버가 %s 를 거절하면 그 계정의 메일만 남는다', async (command) => {
        const idOf = await synchronize(getHub)
        const refused = [idOf(3), idOf(4)]
        const [other]: { id: number }[] = await getHub().sql`SELECT id FROM mail_messages WHERE account_id = 1 ORDER BY id LIMIT 1`
        getServer().refuse(new RegExp(`^${command}`))
        const outcome = await remove([...refused, other?.id ?? 0])
        getServer().refuse()
        expect(outcome).toEqual({ deleted: true, updatedIds: [other?.id ?? 0], remoteFailedIds: refused })
        expect(await readFolders(getHub, refused)).toEqual([INBOX, INBOX])
        expect(getServer().list('INBOX')).toContain(3)
    })

    test('폴더 목록까지 거절하면 폴더가 없어졌다고 보지 않는다', async () => {
        const idOf = await synchronize(getHub)
        getServer().refuse(/^(?:SELECT|LIST)/)
        expect(await remove([idOf(3)])).toEqual({ deleted: true, updatedIds: [], remoteFailedIds: [idOf(3)] })
        getServer().refuse()
    })

    test('서버가 옮기거나 표시하지 못한 메일을 알린다', async () => {
        const idOf = await synchronize(getHub)
        getServer().refuse(/^UID STORE/)
        const starred = await post<Outcome>(`${MESSAGES}/star`, { messageIds: [idOf(3)] })
        expect(starred.data).toEqual({ updated: true, updatedIds: [idOf(3)], remoteFailedIds: [idOf(3)] })
        getServer().refuse()
        const moved = await post<Outcome>(`${MESSAGES}/move`, { messageIds: [idOf(5)], targetFolderId: TRASH })
        expect(moved.data).toEqual({ updated: true, updatedIds: [idOf(5)], remoteFailedIds: [] })
        expect(getServer().list('Trash')).toEqual([1, 2])
        expect(await remove([idOf(5)])).toEqual({ deleted: true, updatedIds: [idOf(5)], remoteFailedIds: [] })
        expect(getServer().list('Trash')).toEqual([1])
    })

    test.each(['UID MOVE', 'SELECT', 'LOGIN'])(
        '이동할 때 서버가 %s 를 거절하면 메일은 원래 폴더에 있고, 번호가 같은 다른 메일을 지우지 않는다',
        async (command) => {
            const idOf = await synchronize(getHub)
            const [moving, sameNumber] = [idOf(4), idOf(4, OTHER)]
            getServer().refuse(new RegExp(`^${command}`))
            const outcome = await post<Outcome>(`${MESSAGES}/move`, { messageIds: [moving], targetFolderId: OTHER })
            expect(await submit(getHub, 'move', { messageId: String(moving), targetFolderId: String(OTHER) })).toBe(
                '/manage/mail/messages?flash=err&code=unknown',
            )
            getServer().refuse()
            expect(outcome.data).toEqual({ updated: true, updatedIds: [], remoteFailedIds: [moving] })
            expect(await readFolders(getHub, [moving, sameNumber])).toEqual([INBOX, OTHER])
            expect(getServer().list('Sent')).toEqual([1, 2, 3, 4])
        },
    )

    test('hub 에만 있는 폴더로도, 그 폴더에서도 옮기지 않아 번호가 같은 메일이 사라지지 않는다', async () => {
        const idOf = await synchronize(getHub)
        const { sql } = getHub()
        await sql`INSERT INTO mail_folders (account_id, remote_folder_id, name, type) VALUES (${SERVER}, '__local_drafts__', 'Drafts', 'drafts')`
        const [folder]: { id: number }[] = await sql`SELECT id FROM mail_folders WHERE remote_folder_id = '__local_drafts__'`
        const local = folder?.id ?? 0
        const move = async (messageIds: number[], targetFolderId: number) =>
            (await post<Outcome>(`${MESSAGES}/move`, { messageIds, targetFolderId })).data
        const sameNumber = [idOf(4), idOf(4, OTHER)]
        expect(await move(sameNumber, local)).toEqual({ updated: true, updatedIds: [], remoteFailedIds: sameNumber })
        expect(await readFolders(getHub, sameNumber)).toEqual([INBOX, OTHER])
        const draft = await post<{ id: number }>('/api/mail/drafts', { accountId: SERVER, subject: '쓰던 글' })
        expect(await move([draft.data.id, idOf(4)], local)).toEqual({ updated: true, updatedIds: [draft.data.id], remoteFailedIds: [idOf(4)] })

        await sql`UPDATE mail_messages SET folder_id = ${local} WHERE id = ${idOf(4)}`
        expect(await move([idOf(4)], OTHER)).toEqual({ updated: true, updatedIds: [], remoteFailedIds: [idOf(4)] })
        expect(await readFolders(getHub, sameNumber)).toEqual([local, OTHER])
        await sql`DELETE FROM mail_messages WHERE folder_id = ${local}`
        await sql`DELETE FROM mail_folders WHERE id = ${local}`
    })

    test('서버가 묻지 않은 번호를 아주 많이 알려도 바로 답한다', async () => {
        const MANY = 20_000_000
        const idOf = await synchronize(getHub)
        const id = idOf(9)
        const start = Date.now()
        getServer().interject(/^UID (?:STORE|MOVE)/, `* OK [COPYUID 1 1:${MANY} 1:${MANY}] copied`)
        const starred = await post<Outcome>(`${MESSAGES}/star`, { messageIds: [id] })
        expect(starred.data).toEqual({ updated: true, updatedIds: [id], remoteFailedIds: [] })
        const moved = await post<Outcome>(`${MESSAGES}/move`, { messageIds: [id], targetFolderId: OTHER })
        expect(moved.data).toEqual({ updated: true, updatedIds: [id], remoteFailedIds: [] })
        getServer().interject()
        expect(Date.now() - start).toBeLessThan(1000)
        const [row]: { folder_id: number; uid: number }[] = await getHub().sql`SELECT folder_id, uid FROM mail_messages WHERE id = ${id}`
        expect([row?.folder_id, row?.uid]).toEqual([OTHER, getServer().list('Sent').at(-1)])
        expect(await remove([id])).toMatchObject({ remoteFailedIds: [] })
        expect(getServer().list('Sent')).toEqual([1, 2, 3, 4])
    })

    test('없어진 폴더의 메일은 지운다', async () => {
        const idOf = await synchronize(getHub)
        getServer().removeFolder('INBOX')
        expect(await remove([idOf(3)])).toEqual({ deleted: true, updatedIds: [idOf(3)], remoteFailedIds: [] })
        expect(await readFolders(getHub, [idOf(3)])).toEqual([undefined])
    })

    test('응답하지 않는 서버의 메일은 남는다', async () => {
        const [row]: { id: number }[] = await getHub().sql`SELECT id FROM mail_messages WHERE account_id = ${SERVER} ORDER BY id LIMIT 1`
        const id = row?.id ?? 0
        getServer().stop()
        expect(await remove([id])).toEqual({ deleted: true, updatedIds: [], remoteFailedIds: [id] })
        expect((await readFolders(getHub, [id]))[0]).toBeNumber()
    })
})

describe('번호를 알려 주지 않는 메일 서버', () => {
    const getHub = useHub({ upstream: MAIL_UPSTREAM })
    const getServer = useImapServer(getHub, { INBOX: 5, Trash: 5 }, { capabilities: [] })
    const { post } = createCalls(getHub)
    const remove = async (messageIds: number[]) => (await post<Outcome>(`${MESSAGES}/delete`, { messageIds })).data

    test('서버가 EXPUNGE 를 거절하면 메일이 남고, 다른 메일을 지울 때도 지워지지 않는다', async () => {
        const idOf = await synchronize(getHub)
        getServer().refuse(/^EXPUNGE/)
        expect(await remove([idOf(1)])).toEqual({ deleted: true, updatedIds: [], remoteFailedIds: [idOf(1)] })
        expect(await readFolders(getHub, [idOf(1)])).toEqual([INBOX])
        getServer().refuse()
        expect(await remove([idOf(2)])).toEqual({ deleted: true, updatedIds: [idOf(2)], remoteFailedIds: [] })
        expect(getServer().list('INBOX')).toEqual([1, 3, 4, 5])
        expect(await remove([idOf(1)])).toEqual({ deleted: true, updatedIds: [idOf(1)], remoteFailedIds: [] })
        expect(getServer().list('INBOX')).toEqual([3, 4, 5])
    })

    test('옮긴 메일은 다음 동기화 때 새 번호로 돌아오고, 번호가 같은 다른 메일은 남는다', async () => {
        const idOf = await synchronize(getHub)
        const moved = await post<Outcome>(`${MESSAGES}/move`, { messageIds: [idOf(3)], targetFolderId: TRASH })
        expect(moved.data).toEqual({ updated: true, updatedIds: [idOf(3)], remoteFailedIds: [] })
        expect([getServer().list('INBOX'), getServer().list('Trash')]).toEqual([
            [4, 5],
            [1, 2, 3, 4, 5, 6],
        ])
        expect(await readFolders(getHub, [idOf(3), idOf(3, TRASH)])).toEqual([undefined, TRASH])
        const findAgain = await synchronize(getHub)
        expect(await remove([findAgain(6, TRASH)])).toMatchObject({ remoteFailedIds: [] })
        expect(getServer().list('Trash')).toEqual([1, 2, 3, 4, 5])
    })

    test('서버가 원본을 바로 지우지 않아도 옮긴 것이고, 사본은 하나만 생긴다', async () => {
        const idOf = await synchronize(getHub)
        const move = async () => post<Outcome>(`${MESSAGES}/move`, { messageIds: [idOf(4)], targetFolderId: TRASH })
        getServer().refuse(/^EXPUNGE/)
        expect((await move()).data).toEqual({ updated: true, updatedIds: [idOf(4)], remoteFailedIds: [] })
        expect((await move()).code).toBe('MAIL_MESSAGE_NOT_FOUND')
        getServer().refuse()
        expect(getServer().list('Trash')).toEqual([1, 2, 3, 4, 5, 7])
        const findAgain = await synchronize(getHub)
        expect([findAgain(4), findAgain(7, TRASH) > 0]).toEqual([0, true])
        expect(await remove([idOf(5)])).toMatchObject({ remoteFailedIds: [] })
        expect(getServer().list('INBOX')).toEqual([])
    })
})

describe('MOVE 가 없는 메일 서버', () => {
    const getHub = useHub({ upstream: MAIL_UPSTREAM })
    const getServer = useImapServer(getHub, { INBOX: 3, Trash: 2 }, { capabilities: ['UIDPLUS'] })
    const { post } = createCalls(getHub)
    const move = async (messageIds: number[]) => (await post<Outcome>(`${MESSAGES}/move`, { messageIds, targetFolderId: TRASH })).data

    test('복사한 뒤 원본을 지우고 새 번호로 저장한다', async () => {
        const idOf = await synchronize(getHub)
        expect(await move([idOf(1)])).toEqual({ updated: true, updatedIds: [idOf(1)], remoteFailedIds: [] })
        expect([getServer().list('INBOX'), getServer().list('Trash')]).toEqual([
            [2, 3],
            [1, 2, 3],
        ])
        expect((await synchronize(getHub))(3, TRASH)).toBe(idOf(1))
    })

    test('원본을 표시하지 못하면 사본을 거두고, 몇 번을 시도해도 늘어나지 않는다', async () => {
        const idOf = await synchronize(getHub)
        getServer().refuse(/^UID STORE 2 /)
        for (const _ of [1, 2, 3]) expect(await move([idOf(2)])).toEqual({ updated: true, updatedIds: [], remoteFailedIds: [idOf(2)] })
        getServer().refuse()
        expect([getServer().list('INBOX'), getServer().list('Trash')]).toEqual([
            [2, 3],
            [1, 2, 3],
        ])
        expect(await readFolders(getHub, [idOf(2)])).toEqual([INBOX])
    })
})

describe('보내기', () => {
    const getHub = useHub({ upstream: MAIL_UPSTREAM })
    const { post } = createCalls(getHub)
    const to = [{ address: 'a@example.test' }]
    const required = { status: 400, code: 'VALIDATION_ERROR', fields: [{ path: 'bodyText', reason: 'required' }] }
    const takeSent = () => {
        const [request = ''] = getHub()
            .takeUpstreamRequests()
            .filter((line) => line.includes('/messages/send '))
        const { message } = JSON.parse(request.slice(request.indexOf('{'))) as { message: { text: string; html: string; subject: string } }
        return message
    }

    test('제목, 본문, 첨부가 모두 비면 보내지 않는다', async () => {
        getHub().takeUpstreamRequests()
        const mail = { accountId: 1, to, subject: '  ' }
        for (const body of [
            {},
            { bodyText: '' },
            { bodyText: ' \n\t' },
            { bodyHtml: null, bodyText: null },
            { bodyHtml: '<!DOCTYPE html><html><head><style>p{}</style></head><body style="margin:0"><p>&nbsp;</p><br></body></html>' },
        ])
            expect(await post(`${MESSAGES}/send`, { ...mail, ...body })).toMatchObject(required)
        for (const body of [{}, { bodyHtml: '<p></p>' }, { bodyText: '' }]) expect(await post(`${MESSAGES}/2/reply`, body)).toMatchObject(required)
        expect(getHub().takeUpstreamRequests()).toEqual([])
    })

    test('하나라도 있으면 보낸다', async () => {
        for (const mail of [
            { subject: '제목' },
            { subject: '', bodyText: '글' },
            { subject: '', bodyHtml: '<p><img src="https://example.test/a.png"></p>' },
        ])
            expect((await post(`${MESSAGES}/send`, { accountId: 1, to, ...mail })).status).toBe(200)
        expect((await post(`${MESSAGES}/2/reply`, { bodyHtml: '<p>답</p>' })).status).toBe(200)
        const missingFile = await post(`${MESSAGES}/send`, { accountId: 1, to, subject: '', attachmentIds: [1] })
        expect(missingFile).toMatchObject({ status: 404, code: 'MAIL_UPLOAD_NOT_FOUND' })
    })

    test('글 없이 전달한다', async () => {
        getHub().takeUpstreamRequests()
        expect((await post(`${MESSAGES}/2/forward`, { to })).status).toBe(200)
        expect(takeSent().text).toStartWith('---------- Forwarded message ----------')
    })

    test('전달하는 글의 줄바꿈이 남고 특수 문자는 글자로 보인다', async () => {
        getHub().takeUpstreamRequests()
        expect((await post(`${MESSAGES}/2/forward`, { to, bodyText: '첫 줄\r\n<b>둘째</b> & 셋째\n\n끝' })).status).toBe(200)
        const sent = takeSent()
        expect(sent.html).toStartWith('첫 줄<br/>&lt;b&gt;둘째&lt;/b&gt; &amp; 셋째<br/><br/>끝<br/>')
        expect(sent.text).toStartWith('첫 줄\n<b>둘째</b> & 셋째\n\n끝\n')
    })

    test('HTML 로 쓴 글은 그대로 전달하고, 비어 있으면 글을 쓴다', async () => {
        getHub().takeUpstreamRequests()
        expect((await post(`${MESSAGES}/2/forward`, { to, bodyHtml: '<p>보세요</p>', bodyText: '안 쓰는 글' })).status).toBe(200)
        expect(takeSent().html).toStartWith('<p>보세요</p><br/>')
        expect((await post(`${MESSAGES}/2/forward`, { to, bodyHtml: '<p></p>', bodyText: '글' })).status).toBe(200)
        expect(takeSent().html).toStartWith('글<br/>')
        const tooLong = await post(`${MESSAGES}/2/forward`, { to, bodyText: '가'.repeat(1_000_001) })
        expect(tooLong).toMatchObject({ status: 400, fields: [{ path: 'bodyText', reason: 'too_long' }] })
    })
})
