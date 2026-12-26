import type { CapturedResponse, CompareCase, CompareSuite, RequestSpec, ServerAction } from '../../../types'

const TRIP_ACTIONS = 'src/entities/trip/trip/trip.action.ts'
const FAVORITE_ACTIONS = 'src/entities/trip/trip/trip-favorite.action.ts'

const NEW_TRIP = {
    title: '도쿄 여행',
    destination: '도쿄',
    startDate: '2026-04-01',
    endDate: '2026-04-03',
    destinations: [{ countryCode: 'JP', city: '도쿄' }],
}

const get = (name: string, path: string, actor?: string): CompareCase<string> => ({ name, request: { path, actor } })

/** The original is called through a function and the new hub through an address, so a case names both. */
const act = (action: ServerAction, method: string, path: string, json?: unknown, actor?: string): RequestSpec<string> => ({
    action,
    path,
    actor,
    rust: { method, json },
})
const create = (input: unknown, actor?: string) =>
    act({ file: TRIP_ACTIONS, name: 'createTripAction', args: [input] }, 'POST', '/api/trips', input, actor)

const readTripId = ({ body }: CapturedResponse) => {
    const { data }: { data?: { id?: string } } = JSON.parse(body)
    return { trip: data?.id ?? '' }
}

export const tripSuite: CompareSuite<string> = {
    name: 'trips',
    cases: [
        { ...get('세션', '/api/auth/get-session', 'owner'), intended: { status: 200, reason: '세션의 답은 모든 사이트가 같은 모양이다' } },
        get('목록 비로그인', '/api/trips'),
        get('빈 목록', '/api/trips', 'owner'),
        { name: '만들기 비로그인', request: create(NEW_TRIP) },
        { name: '틀린 기간', request: create({ ...NEW_TRIP, endDate: '2026-03-01' }, 'owner') },
        { name: '만들기', request: create(NEW_TRIP, 'owner'), save: readTripId },
        get('목록', '/api/trips', 'owner'),
        { name: '상세', request: ({ trip }) => ({ path: `/api/trips/${trip}`, actor: 'owner' }) },
        { name: '남의 상세', request: ({ trip }) => ({ path: `/api/trips/${trip}`, actor: 'other' }) },
        {
            name: '별표',
            request: ({ trip = '' }) =>
                act(
                    { file: FAVORITE_ACTIONS, name: 'toggleFavoriteAction', args: [trip, true] },
                    'PUT',
                    `/api/trips/${trip}/favorite`,
                    { isFavorite: true },
                    'owner',
                ),
        },
        get('별표한 목록', '/api/trips/favorites', 'owner'),
        {
            name: '남의 여행 지우기',
            request: ({ trip = '' }) =>
                act({ file: TRIP_ACTIONS, name: 'deleteTripAction', args: [trip] }, 'DELETE', `/api/trips/${trip}`, undefined, 'other'),
        },
        {
            name: '지우기',
            request: ({ trip = '' }) =>
                act({ file: TRIP_ACTIONS, name: 'deleteTripAction', args: [trip] }, 'DELETE', `/api/trips/${trip}`, undefined, 'owner'),
        },
        get('공개 API 의 명세', '/api/v1/openapi.json'),
        get('토큰 없는 공개 API', '/api/v1/trips'),
    ],
}
