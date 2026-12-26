import { defineGolden } from '../../golden/types'

const SITE = 'https://trip.gumyo.net'

export const TRIP_GOLDEN = [
    defineGolden<{ method: string; path: string; body: unknown }>({
        name: 'request-fingerprint',
        file: 'src/entities/trip/developer-api/idempotency.ts',
        inputs: () => [
            { method: 'POST', path: '/api/v1/trips', body: { title: '도쿄 여행', nights: 2, ratio: 0.1 } },
            { method: 'POST', path: '/api/v1/trips', body: { nights: 2, title: '도쿄 여행', ratio: 0.1 } },
            { method: 'POST', path: '/api/v1/trips?dry=1', body: null },
            { method: 'DELETE', path: '/sites/trip/api/v1/trips/1', body: null },
            { method: 'PUT', path: '/api/v1/trips/%ED%95%9C', body: { text: '" \\ \n \u{2028}', large: 1e21, small: 1e-7 } },
        ],
        call: ({ requestFingerprint }, { method, path, body }) => requestFingerprint?.(new Request(`${SITE}${path}`, { method }), body),
    }),
    defineGolden({
        name: 'revision-etag',
        file: 'src/entities/trip/developer-api/handler.ts',
        inputs: () => [0, 1, 42, 4_294_967_296],
        call: ({ etagForRevision }, revision) => etagForRevision?.(revision),
    }),
]
