import type { HubEndpoint } from './types'

const CALENDAR = '/api/calendar'
const MANAGEMENT = `${CALENDAR}/admin`

/** Endpoints of the calendar. */
export const CALENDAR_ENDPOINTS: HubEndpoint[] = [
    { method: 'GET', path: `${CALENDAR}/events/search`, access: 'login', foreign: { path: `${CALENDAR}/events/search`, status: 200 } },
    {
        method: 'PUT',
        path: `${CALENDAR}/groups/order`,
        access: 'login',
        foreign: { path: `${CALENDAR}/groups/order`, json: { groupIds: ['compare-group-admin'] } },
    },
    // The request cannot name a subscription. Its own tests make sure that others keep theirs.
    { method: 'PATCH', path: `${CALENDAR}/subscription`, access: 'login', foreign: 'none' },
    ...['events', 'groups', 'subscriptions', 'deleted-events'].map((name): HubEndpoint => ({
        method: 'GET',
        path: `${MANAGEMENT}/${name}`,
        access: ['admin'],
    })),
    { method: 'PATCH', path: `${MANAGEMENT}/subscriptions/:id`, access: ['admin'] },
]
