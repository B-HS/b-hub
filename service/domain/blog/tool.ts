import type { SiteTool } from '../../../db/schema'
import { siteToolResponseSchema } from '../../../dto/blog/tool'

type SiteToolRow = Pick<SiteTool, 'id' | 'slug' | 'label' | 'href' | 'icon' | 'sortOrder'>

type ToolServiceDb = {
    getVisibleSiteTools: () => Promise<SiteToolRow[]>
}

type ToolServiceDeps = {
    db: ToolServiceDb
}

export const createToolService = (deps: ToolServiceDeps) => ({
    listPublic: async () => {
        const rows = await deps.db.getVisibleSiteTools()
        return rows.flatMap((row) => {
            const parsed = siteToolResponseSchema.safeParse(row)
            return parsed.success ? [parsed.data] : []
        })
    },
})

export type ToolService = ReturnType<typeof createToolService>
