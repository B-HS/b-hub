import { spawn } from 'bun'
import { ImapFlow } from 'imapflow'
import { REPOSITORY_DIR, SIDES, SIDE_CONFIG, type Side } from './config'
import type { MailboxSeed } from './types'

export const MAILBOX_TABLE = '메일 서버'
const UNSELECTABLE_FLAGS = ['\\NonExistent', '\\Noselect']
const START_ATTEMPTS = 50
const START_POLL_MS = 100
const CREDENTIALS = { user: 'me', pass: 'compare-password' }

const createClient = async (side: Side, attempts = START_ATTEMPTS): Promise<ImapFlow> => {
    const client = new ImapFlow({ host: '127.0.0.1', port: SIDE_CONFIG[side].imapPort, secure: false, auth: CREDENTIALS, logger: false })
    client.on('error', () => undefined)
    try {
        await client.connect()
        return client
    } catch (error) {
        if (attempts === 0) throw error
        await Bun.sleep(START_POLL_MS)
        return createClient(side, attempts - 1)
    }
}

export const resetMailboxes = async (seed: MailboxSeed) => {
    const child = spawn(['docker', 'compose', 'restart', '--timeout', '0', 'imap', 'imap-rust'], {
        cwd: REPOSITORY_DIR,
        stdout: 'ignore',
        stderr: 'ignore',
    })
    if ((await child.exited) !== 0) throw new Error('메일 서버 재시작 실패')
    await Promise.all(
        SIDES.map(async (side) => {
            const client = await createClient(side)
            for (const { folder, messages } of seed) {
                if (!(await client.list()).some(({ path }) => path === folder)) await client.mailboxCreate(folder)
                for (const { source, flags, receivedAt } of messages) await client.append(folder, Buffer.from(source), flags, new Date(receivedAt))
            }
            await client.logout()
        }),
    )
}

export const readMailbox = async (side: Side) => {
    const client = await createClient(side)
    const folders = (await client.list())
        .filter(({ flags }) => !UNSELECTABLE_FLAGS.some((flag) => flags.has(flag)))
        .map(({ path }) => path)
        .toSorted()
    const rows: string[] = []
    for (const folder of folders) {
        const lock = await client.getMailboxLock(folder, { readOnly: true })
        try {
            for await (const { uid, flags, envelope } of client.fetch('1:*', { uid: true, flags: true, envelope: true })) {
                const shown = [...(flags ?? [])].filter((flag) => flag !== '\\Recent').toSorted()
                rows.push(JSON.stringify({ folder, uid, flags: shown, subject: envelope?.subject ?? null }))
            }
        } finally {
            lock.release()
        }
    }
    await client.logout()
    return new Map([[MAILBOX_TABLE, rows]])
}
