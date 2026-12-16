import { Hono } from 'hono'
import { describeRoute } from 'hono-openapi'
import { withErrorHandling } from '../../lib/with-error-handling'
import { successResponse } from '../../lib/api-response'
import type { SiteLinkService } from '../../service/domain/blog/site-link'

type SiteLinkRouteDeps = {
    siteLinkService: SiteLinkService
}

export const createSiteLinkRoute = (deps: SiteLinkRouteDeps) => {
    const route = new Hono()

    route.get(
        '/',
        describeRoute({
            tags: ['Blog'],
            summary: '사이트 링크(소개 · TOOLS) 조회',
            responses: { 200: { description: '구역별로 숨기지 않은 링크를 정렬 순서대로' } },
        }),
        withErrorHandling(async (c) => {
            const siteLinks = await deps.siteLinkService.listPublic()
            return c.json(successResponse(siteLinks))
        }),
    )

    return route
}
