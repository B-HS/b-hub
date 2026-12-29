import type { HubEndpoint } from './endpoints/types'

/** Texts that only occur in what belongs to the administrator. */
export const OWNER_SECRETS = ['secret@example.test', 'admin@naver.test', '관리자 회의', '관리자 일정', 'admin.txt', '관리자 지시', '관리자 메모']

/**
 * Endpoints that might show or change the belongings of somebody else. Requests name them in the address, the query or the body,
 * and a list that forgets whose it is needs no name at all.
 */
export const canNameBelongings = ({ access }: HubEndpoint) => access === 'login'
