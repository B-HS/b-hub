import { createRichTextGolden } from '../../golden/rich-text'
import { defineGolden } from '../../golden/types'
import { TRIP_AI_GOLDEN } from './golden-ai'
import { TRIP_COMMUNITY_GOLDEN } from './golden-community'
import { TRIP_CONTENT_GOLDEN } from './golden-content'
import { IMAGE_GOLDEN } from './golden-images'
import { TRIP_VISITOR_GOLDEN } from './golden-visitors'

const SITE = 'https://trip.gumyo.net'

export const TRIP_GOLDEN = [
    IMAGE_GOLDEN,
    createRichTextGolden({
        file: 'src/entities/trip/community/community-rich-text-policy.ts',
        name: 'COMMUNITY_RICH_TEXT_POLICY',
        image: 'https://cdn.example.com/a.png',
    }),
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
    ...TRIP_CONTENT_GOLDEN,
    ...TRIP_VISITOR_GOLDEN,
    ...TRIP_COMMUNITY_GOLDEN,
    ...TRIP_AI_GOLDEN,
]
