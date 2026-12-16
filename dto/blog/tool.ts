import { z } from 'zod'
import { SITE_TOOL_ICONS } from '../../lib/site-tool-icon'

const SITE_TOOL_HREF_PROTOCOL = /^https$/

export const siteToolResponseSchema = z.object({
    id: z.number().int().positive(),
    slug: z.string(),
    label: z.string(),
    href: z.url({ protocol: SITE_TOOL_HREF_PROTOCOL }),
    icon: z.enum(SITE_TOOL_ICONS),
    sortOrder: z.number().int(),
})

export type SiteToolResponse = z.infer<typeof siteToolResponseSchema>
