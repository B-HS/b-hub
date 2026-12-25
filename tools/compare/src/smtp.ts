import { SIDE_CONFIG, type Side } from './config'
import { describeMail } from './mail-message'

const LINE_END = '\r\n'
const DATA_END = '\r\n.\r\n'
const REFUSED_RECIPIENT = 'refused@example.test'

type Session = { buffer: string; isReceivingData: boolean; from: string; to: string[] }

const readAddress = (line: string) => line.match(/<([^>]*)>/)?.[1] ?? ''

export const createSmtpServer = (side: Side, record: (request: string) => void) => createSmtpServerAt(SIDE_CONFIG[side].smtpPort, record)

export const createSmtpServerAt = (port: number, record: (request: string) => void) => {
    const finish = async ({ from, to }: Session, data: string) => {
        const source = Buffer.from(data.replaceAll(/^\.\./gm, '.'), 'latin1')
        record(`SMTP ${JSON.stringify({ from, recipients: to.toSorted(), ...(await describeMail(source)) })}`)
    }

    const answer = (session: Session, line: string) => {
        const command = line.split(' ')[0]?.toUpperCase()
        if (command === 'EHLO') return `250-smtp.test${LINE_END}250-8BITMIME${LINE_END}250 AUTH PLAIN LOGIN`
        if (command === 'AUTH') {
            const [, user, password] = Buffer.from(line.split(' ')[2] ?? '', 'base64')
                .toString()
                .split('\0')
            return user === 'me' && password === 'compare-password' ? '235 2.7.0 ok' : '535 5.7.8 authentication failed'
        }
        if (command === 'MAIL') {
            session.from = readAddress(line)
            session.to = []
            return '250 2.1.0 ok'
        }
        if (command === 'RCPT') {
            const address = readAddress(line)
            if (address === REFUSED_RECIPIENT) return '550 5.1.1 no such user'
            session.to = [...session.to, address]
            return '250 2.1.5 ok'
        }
        if (command === 'DATA') {
            session.isReceivingData = true
            return '354 go on'
        }
        if (command === 'QUIT') return '221 2.0.0 bye'
        return command === 'RSET' || command === 'NOOP' ? '250 2.0.0 ok' : '502 5.5.1 unknown command'
    }

    const server = Bun.listen<Session>({
        hostname: '127.0.0.1',
        port,
        socket: {
            open: (socket) => {
                socket.data = { buffer: '', isReceivingData: false, from: '', to: [] }
                socket.write(`220 smtp.test ready${LINE_END}`)
            },
            data: async (socket, chunk) => {
                const session = socket.data
                session.buffer += Buffer.from(chunk).toString('latin1')
                while (true) {
                    const end = session.isReceivingData ? DATA_END : LINE_END
                    const position = session.buffer.indexOf(end)
                    if (position < 0) return
                    const text = session.buffer.slice(0, position)
                    session.buffer = session.buffer.slice(position + end.length)
                    if (session.isReceivingData) {
                        session.isReceivingData = false
                        await finish(session, text)
                        socket.write(`250 2.0.0 queued${LINE_END}`)
                        continue
                    }
                    socket.write(`${answer(session, text)}${LINE_END}`)
                }
            },
        },
    })

    return { stop: () => server.stop(true) }
}
