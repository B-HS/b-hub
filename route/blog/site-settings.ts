import { Hono } from 'hono'
import { describeRoute } from 'hono-openapi'
import { withErrorHandling } from '../../lib/with-error-handling'
import { successResponse } from '../../lib/api-response'
import type { SiteSettingsService } from '../../service/domain/blog/site-settings'

type SiteSettingsRouteDeps = {
    siteSettingsService: SiteSettingsService
}

export const createSiteSettingsRoute = (deps: SiteSettingsRouteDeps) => {
    const route = new Hono()

    route.get(
        '/',
        describeRoute({
            tags: ['Blog'],
            summary: '사이트 설정(프로필 · 소개 · TOOLS) 조회',
            responses: { 200: { description: '프로필(없으면 null)과 구역별로 숨기지 않은 링크를 정렬 순서대로' } },
        }),
        withErrorHandling(async (c) => {
            const siteSettings = await deps.siteSettingsService.getPublic()
            return c.json(successResponse(siteSettings))
        }),
    )

    return route
}
