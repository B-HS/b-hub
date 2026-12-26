import type { HubEndpoint } from '../endpoints/types'
import type { Visitor } from '../roles'
import { CONSOLE_ORIGIN, type ApiRequest } from './request'

/** The site whose pages may use an endpoint. */
export const findOwnOrigin = ({ visitors }: HubEndpoint) => visitors?.origin ?? CONSOLE_ORIGIN

/** What a request has that somebody sends to an endpoint, whichever way its application recognizes them. */
export const identify = ({ visitors }: Pick<HubEndpoint, 'visitors'>, visitor: Visitor): Pick<ApiRequest, 'actor' | 'headers'> => {
    if (visitor === 'nobody') return {}
    return visitors ? { headers: visitors.createHeaders(visitor) } : { actor: visitor }
}

/** Whether browsers send what recognizes the visitor along with requests of other sites. */
export const usesCookies = ({ visitors }: HubEndpoint) => visitors === undefined || visitors.createHeaders('user').cookie !== undefined
