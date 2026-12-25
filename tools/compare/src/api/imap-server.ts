import type { Socket } from 'bun'
import { afterAll, beforeAll } from 'bun:test'
import type { Hub } from './server'

const LINE_END = '\r\n'
const FLAGS_PATTERN = /^([+-])FLAGS(?:\.SILENT)? \((.*)\)$/
const SOURCE_DATE = 'Mon, 1 Jun 2026 09:00:00 +0000'
const RECEIVED_AT = '01-Jun-2026 09:00:05 +0000'

type Folder = { nextUid: number; messages: Map<number, Set<string>> }
type Session = { buffer: string; folder: string; queue: Promise<void>; unsent: Uint8Array }

/** Sockets only take as much at once as fits, and say when there is room for more. */
const flush = (socket: Socket<Session>) => {
    const { unsent } = socket.data
    if (unsent.length > 0) socket.data.unsent = unsent.subarray(Math.max(socket.write(unsent), 0))
}
const send = (socket: Socket<Session>, text: string) => {
    socket.data.unsent = Buffer.concat([socket.data.unsent, Buffer.from(text)])
    flush(socket)
}

const unquote = (text: string) => text.replaceAll(/^"|"$/g, '')

/** The only file in any message, as the part with the number 2. */
const FILE = ['Content-Type: text/plain; name="memo.txt"', 'Content-Transfer-Encoding: base64', '', ''].join(LINE_END)
const FILE_CONTENT = Buffer.from('메모').toString('base64')

const createLiteral = (text: string) => `{${text.length}}${LINE_END}${text}`
const createSource = (folder: string, uid: number, date: string, text: string) =>
    [
        `From: sender@example.test`,
        'To: me@mail.test',
        `Subject: ${folder} ${uid}`,
        `Date: ${date}`,
        `Message-ID: <${folder}-${uid}@example.test>`,
        '',
        `Body ${uid}`,
        text,
    ].join(LINE_END)

type ImapServerOptions = {
    /** What the server can do in addition to the basics. */
    capabilities?: string[]
}

/**
 * A small IMAP server that only exists for a test. It knows what the hub asks for, lets everybody in, and can be told to refuse
 * commands or to keep the hub waiting.
 */
export const startImapServer = (counts: Record<string, number>, { capabilities = ['MOVE', 'UIDPLUS'] }: ImapServerOptions = {}) => {
    const createFolder = (count: number): Folder => ({
        nextUid: count + 1,
        messages: new Map(Array.from({ length: count }, (_, index) => [index + 1, new Set<string>()])),
    })
    const state = {
        folders: new Map(Object.entries(counts).map(([name, count]) => [name, createFolder(count)])),
        refused: undefined as RegExp | undefined,
        held: undefined as { pattern: RegExp; end: Promise<void> } | undefined,
        interjection: undefined as { pattern: RegExp; line: string } | undefined,
        commands: [] as string[],
        date: SOURCE_DATE,
        text: '',
    }
    const removeDeleted = (folder: Folder, uids: number[]) => {
        for (const uid of uids) if (folder.messages.get(uid)?.has('\\Deleted')) folder.messages.delete(uid)
        return []
    }
    /** Puts messages into another folder. Only some servers tell which numbers they got there. */
    const copy = (folder: Folder, uids: number[], target: Folder) => {
        const pairs = uids.map((uid) => {
            const newUid = target.nextUid
            target.nextUid += 1
            target.messages.set(newUid, new Set(folder.messages.get(uid)))
            return [uid, newUid] as const
        })
        if (pairs.length === 0 || !capabilities.includes('UIDPLUS')) return []
        return [`* OK [COPYUID 1 ${pairs.map(([uid]) => uid).join(',')} ${pairs.map(([, uid]) => uid).join(',')}] copied`]
    }

    const readSet = (folder: Folder, set: string) => {
        const last = Math.max(...folder.messages.keys(), 0)
        const ranges = set.split(',').map((range) => range.split(':').map((end) => (end === '*' ? last : Number(end))))
        return [...folder.messages.keys()].filter((uid) =>
            ranges.some(([from = 0, to = from]) => uid >= Math.min(from, to) && uid <= Math.max(from, to)),
        )
    }

    const answerForMessages = (folder: Folder, folderName: string, command: string): string[] | undefined => {
        const [, action = '', rest = ''] = /^UID (\w+) (.*)$/.exec(command) ?? []
        const [set = '', argument = ''] = [rest.split(' ')[0], rest.slice(rest.indexOf(' ') + 1)]
        if (action === 'SEARCH') return [`* SEARCH ${readSet(folder, argument).join(' ')}`]
        if (action === 'FETCH')
            return readSet(folder, set).map((uid, index) => {
                if (argument.includes('.MIME]'))
                    return `* ${index + 1} FETCH (UID ${uid} BODY[2.MIME] ${createLiteral(FILE)} BODY[2] ${createLiteral(FILE_CONTENT)})`
                const source = createLiteral(createSource(folderName, uid, state.date, state.text))
                const flags = [...(folder.messages.get(uid) ?? [])].join(' ')
                return `* ${index + 1} FETCH (UID ${uid} FLAGS (${flags}) INTERNALDATE "${RECEIVED_AT}" BODY[] ${source})`
            })
        if (action === 'STORE') {
            const [, sign, flag = ''] = FLAGS_PATTERN.exec(argument) ?? []
            for (const uid of readSet(folder, set)) folder.messages.get(uid)?.[sign === '+' ? 'add' : 'delete'](flag)
            return []
        }
        if (action === 'EXPUNGE') return removeDeleted(folder, readSet(folder, set))
        if (action === 'COPY' || action === 'MOVE') {
            const target = state.folders.get(unquote(argument))
            if (!target) return undefined
            const uids = readSet(folder, set)
            const answer = copy(folder, uids, target)
            if (action === 'MOVE') for (const uid of uids) folder.messages.delete(uid)
            return answer
        }
        return undefined
    }

    /** Returns the lines before the final one, or nothing if the command cannot be carried out. */
    const answer = (session: Session, command: string): string[] | undefined => {
        const [name = '', argument = ''] = [command.split(' ')[0], command.slice(command.indexOf(' ') + 1)]
        if (name === 'LOGIN' || name === 'NOOP') return []
        if (name === 'LOGOUT') return ['* BYE']
        if (name === 'CAPABILITY') return [`* CAPABILITY ${['IMAP4rev1', ...capabilities].join(' ')}`]
        if (name === 'LIST') return [...state.folders.keys()].map((folder) => `* LIST (\\HasNoChildren) "/" "${folder}"`)
        if (name === 'STATUS') {
            const folder = /^"([^"]*)"/.exec(argument)?.[1] ?? ''
            return [`* STATUS "${folder}" (MESSAGES ${state.folders.get(folder)?.messages.size ?? 0} UNSEEN 0)`]
        }
        if (name === 'SELECT' || name === 'EXAMINE') {
            session.folder = unquote(argument)
            const folder = state.folders.get(session.folder)
            return folder && [`* ${folder.messages.size} EXISTS`, '* 0 RECENT', '* FLAGS (\\Seen \\Flagged \\Deleted)', '* OK [UIDVALIDITY 1] ok']
        }
        const folder = state.folders.get(session.folder)
        if (folder && name === 'EXPUNGE') return removeDeleted(folder, [...folder.messages.keys()])
        return folder && answerForMessages(folder, session.folder, command)
    }

    const server = Bun.listen<Session>({
        hostname: '127.0.0.1',
        port: 0,
        socket: {
            open: (socket) => {
                socket.data = { buffer: '', folder: '', queue: Promise.resolve(), unsent: new Uint8Array() }
                send(socket, `* OK ready${LINE_END}`)
            },
            drain: flush,
            data: (socket, chunk) => {
                const session = socket.data
                const lines = `${session.buffer}${Buffer.from(chunk).toString()}`.split(LINE_END)
                session.buffer = lines.pop() ?? ''
                const respond = async (line: string) => {
                    const [tag = '', command = ''] = [line.split(' ')[0], line.slice(line.indexOf(' ') + 1)]
                    state.commands = [...state.commands, command]
                    if (state.held?.pattern.test(command)) await state.held.end
                    const found = state.refused?.test(command) ? undefined : answer(session, command)
                    const end = found ? 'OK done' : 'NO refused'
                    const interjected = state.interjection?.pattern.test(command) ? [state.interjection.line] : []
                    send(socket, [...interjected, ...(found ?? []), `${tag} ${end}`, ''].join(LINE_END))
                }
                for (const line of lines) session.queue = session.queue.then(async () => respond(line))
            },
        },
    })

    return {
        port: server.port,
        /** The numbers of the messages in a folder. */
        list: (folder: string) => [...(state.folders.get(folder)?.messages.keys() ?? [])],
        removeFolder: (folder: string) => state.folders.delete(folder),
        /** Says that all messages were written at another time, until this is called again. */
        setDate: (date = SOURCE_DATE) => {
            state.date = date
        },
        /** Writes something at the end of all messages, until this is called again. */
        setText: (text = '') => {
            state.text = text
        },
        listCommands: () => state.commands,
        takeCommands: () => {
            const { commands } = state
            state.commands = []
            return commands
        },
        /** Refuses the commands that match, until this is called again. */
        refuse: (pattern?: RegExp) => {
            state.refused = pattern
        },
        /** Sends another line before the answers to commands that match, until this is called again. */
        interject: (pattern?: RegExp, line = '') => {
            state.interjection = pattern && { pattern, line }
        },
        /** Keeps the hub waiting for the answers to commands that match. Returns how to go on. */
        hold: (pattern: RegExp) => {
            const { promise, resolve } = Promise.withResolvers<void>()
            state.held = { pattern, end: promise }
            return () => {
                state.held = undefined
                resolve()
            }
        },
        stop: () => server.stop(true),
    }
}

type ImapServer = ReturnType<typeof startImapServer>

/** Runs an IMAP server for the tests of a file or a group, where the accounts with a server of their own have their mailbox. */
export const useImapServer = (getHub: () => Hub, counts: Record<string, number>, options?: ImapServerOptions) => {
    const state: { server?: ImapServer } = {}
    beforeAll(async () => {
        state.server = startImapServer(counts, options)
        await getHub().sql`UPDATE mail_accounts SET imap_port = ${state.server.port} WHERE imap_host = '127.0.0.1'`
    })
    afterAll(() => {
        state.server?.stop()
    })
    return () => {
        if (!state.server) throw new Error('메일 서버가 없습니다')
        return state.server
    }
}
