import { Hono } from 'hono'
import { describeRoute } from 'hono-openapi'
import { withErrorHandling } from '../../lib/with-error-handling'
import { successResponse } from '../../lib/api-response'
import type { ToolService } from '../../service/domain/blog/tool'

type ToolRouteDeps = {
    toolService: ToolService
}

export const createToolRoute = (deps: ToolRouteDeps) => {
    const route = new Hono()

    route.get(
        '/',
        describeRoute({
            tags: ['Blog'],
            summary: '사이트 TOOLS 목록 조회',
            responses: { 200: { description: '숨기지 않은 TOOLS 를 정렬 순서대로' } },
        }),
        withErrorHandling(async (c) => {
            const tools = await deps.toolService.listPublic()
            return c.json(successResponse({ tools }))
        }),
    )

    return route
}
