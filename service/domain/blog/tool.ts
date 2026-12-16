import { siteToolResponseSchema } from '../../../dto/blog/tool'

type SiteToolRow = {
    id: number
    slug: string
    label: string
    href: string
    icon: string
    sortOrder: number
}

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
