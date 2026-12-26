import { resolve } from 'node:path'
import golden from '../../../../golden/trip/image-size.json'
import type { CapturedResponse, CompareCase, CompareSuite, Saved } from '../../../types'

const READS = resolve(import.meta.dir, '../origin-reads.ts')
const TRIP_ACTIONS = 'src/entities/trip/trip/trip.action.ts'
const USER_ID = {
    owner: '0a000000-0000-4000-8000-000000000001',
    other: '0a000000-0000-4000-8000-000000000002',
    unverified: '0a000000-0000-4000-8000-000000000003',
}
const TRIP_ID = '0c000000-0000-4000-8000-000000000001'
const MEGABYTE = 1024 * 1024
const PNG_SIDES_OFFSET = 16

type Case = CompareCase<string>
type Upload = { content: Uint8Array<ArrayBuffer>; type?: string; purpose?: string; actor?: string; headers?: Record<string, string> }

const pictureOf = (name: string) => {
    const content = golden.cases.find(({ input }) => input.name === name)?.input.content
    if (!content) throw new Error(`그림이 없습니다: ${name}`)
    return Uint8Array.from(Buffer.from(content, 'base64'))
}

/** A picture that says it is this large, although there is not that much in it. */
const pngOf = (width: number, height: number) => {
    const content = pictureOf('png')
    const view = new DataView(content.buffer)
    view.setUint32(PNG_SIDES_OFFSET, width)
    view.setUint32(PNG_SIDES_OFFSET + 4, height)
    return content
}

/** The original takes the type from the part of the form in Node.js. Bun, which runs it here, takes it from the name of the file. */
const createForm = ({ content, type = 'image/png', purpose = 'booking' }: Upload) => {
    const form = new FormData()
    form.append('file', new File([content], `picture.${type.replace('image/', '').toLowerCase()}`, { type }))
    form.append('purpose', purpose)
    return form
}

const readData = ({ body }: CapturedResponse) => JSON.parse(body).data ?? {}
const savePicture =
    (name: string) =>
    (response: CapturedResponse): Saved => {
        const { id = '', url = '' } = readData(response)
        return { [`${name}.id`]: id, [`${name}.url`]: url }
    }

const upload = (name: string, input: Upload, saved?: string): Case => ({
    name: `올리기: ${name}`,
    request: { method: 'POST', path: '/api/uploads', actor: input.actor ?? 'owner', headers: input.headers, createForm: () => createForm(input) },
    save: saved === undefined ? undefined : savePicture(saved),
})

const acceptInvites = (name: string, actor: keyof typeof USER_ID): Case => ({
    name: `초대 받기: ${name}`,
    request: {
        action: { file: READS, name: 'acceptInvites', args: [USER_ID[actor]] },
        path: '/api/me/invites/accept',
        actor,
        rust: { method: 'POST' },
    },
})

const get = (name: string, path: string, actor?: string): Case => ({ name, request: { path, actor } })

const saveBookings = (name: string, names: string[]): Case => ({
    name,
    request: (saved) => {
        const attachments = names.map((picture) => ({ kind: 'image', url: saved[`${picture}.url`], uploadId: saved[`${picture}.id`] }))
        const bookings = [{ title: '예매', attachments }]
        return {
            action: { file: TRIP_ACTIONS, name: 'saveBookingsAction', args: [TRIP_ID, bookings] },
            path: `/api/trips/${TRIP_ID}/bookings`,
            actor: 'owner',
            rust: { method: 'PUT', json: bookings },
        }
    },
})

const withPurpose = (purpose?: string, file?: string) => () => {
    const form = new FormData()
    if (purpose !== undefined) form.append('purpose', purpose)
    if (file !== undefined) form.append('file', file)
    return form
}

const post = (name: string, form: () => FormData): Case => ({
    name: `올리기: ${name}`,
    request: { method: 'POST', path: '/api/uploads', actor: 'owner', createForm: form },
})

export const tripVisitorSuite: CompareSuite<string> = {
    name: 'trip-visitors',
    cases: [
        acceptInvites('확인하지 않은 이메일', 'unverified'),
        acceptInvites('초대가 없는 사람', 'owner'),
        acceptInvites('두 여행', 'other'),
        acceptInvites('다시', 'other'),
        get('초대받은 사람의 목록', '/api/trips', 'other'),
        get('초대받은 여행', `/api/trips/${TRIP_ID}`, 'other'),
        get('구성원과 남은 초대', `/api/trips/${TRIP_ID}/members`, 'owner'),
        ...golden.cases.map(({ input, output }) =>
            upload(input.name, { content: pictureOf(input.name), type: 'mime' in output ? output.mime : 'image/png', actor: 'other' }),
        ),
        upload('비로그인', { content: pictureOf('png'), actor: '' }),
        upload('다른 출처', { content: pictureOf('png'), headers: { origin: 'https://evil.gumyo.net' } }),
        upload('빈 파일', { content: new Uint8Array() }),
        upload('3MB', { content: new Uint8Array([...pictureOf('png'), ...new Uint8Array(3 * MEGABYTE - pictureOf('png').length)]) }),
        upload('3MB 를 넘는 파일', { content: new Uint8Array(3 * MEGABYTE + 1) }),
        upload('아주 큰 파일', { content: new Uint8Array(4 * MEGABYTE) }),
        upload('받지 않는 형식', { content: pictureOf('png'), type: 'image/heic' }),
        upload('대문자 형식', { content: pictureOf('png'), type: 'IMAGE/PNG' }),
        upload('다른 형식', { content: pictureOf('png'), type: 'image/jpeg' }),
        upload('그림이 아닌 파일', { content: new TextEncoder().encode('<svg/>') }),
        upload('화소 상한', { content: pngOf(10_000, 5_000) }),
        upload('화소 상한 초과', { content: pngOf(10_000, 5_001) }),
        upload('모르는 용도', { content: pictureOf('png'), purpose: 'other' }),
        ...['avatar', 'banner', 'post'].map((purpose) => upload(`용도 ${purpose}`, { content: pictureOf('png'), purpose })),
        post('빈 양식', withPurpose()),
        post('파일 없음', withPurpose('avatar')),
        post('글자로 보낸 파일', withPurpose('avatar', 'a')),
        { name: '올리기: 양식이 아닌 본문', request: { method: 'POST', path: '/api/uploads', actor: 'owner', json: {} } },
        upload('첫 그림', { content: pictureOf('png') }, 'first'),
        upload('둘째 그림', { content: pictureOf('gif'), type: 'image/gif' }, 'second'),
        saveBookings('그림 붙이기', ['first', 'second', 'first']),
        saveBookings('두 번 붙인 그림 하나만 떼기', ['second', 'first']),
        saveBookings('그림 떼기', ['second']),
        {
            name: '여행 지우기',
            request: {
                action: { file: TRIP_ACTIONS, name: 'deleteTripAction', args: [TRIP_ID] },
                path: `/api/trips/${TRIP_ID}`,
                actor: 'owner',
                rust: { method: 'DELETE' },
            },
        },
        upload('저장소가 거절', { content: pictureOf('webp'), type: 'image/webp' }),
    ],
    upstream: [{ match: /^PUT .*\.webp/, status: 403, body: '' }],
}
