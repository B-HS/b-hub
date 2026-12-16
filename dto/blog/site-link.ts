import { z } from 'zod'
import { SITE_TOOL_ICONS } from '../../lib/site-tool-icon'
import type { SiteLinkSection } from '../../lib/site-link-section'

const SITE_LINK_LABEL_MAX_LENGTH = 100
const SITE_LINK_HREF_MAX_LENGTH = 500
const SITE_LINK_VERSION_MAX_LENGTH = 128
const MAILTO_PROTOCOL = 'mailto:'

export const SITE_LINK_SECTION_MAX_COUNT = 30

const SITE_LINK_HREF_PROTOCOL = {
    about: /^(https|mailto)$/,
    tools: /^https$/,
} as const satisfies Record<SiteLinkSection, RegExp>

const hasMailtoAddress = (href: string) => {
    if (!URL.canParse(href)) return false
    const url = new URL(href)
    return url.protocol !== MAILTO_PROTOCOL || z.email().safeParse(url.pathname).success
}

const createSiteLinkResponseSchema = (section: SiteLinkSection) =>
    z.object({
        id: z.number().int().positive(),
        slug: z.string(),
        label: z.string(),
        href: z.url({ protocol: SITE_LINK_HREF_PROTOCOL[section] }).refine(hasMailtoAddress),
        icon: z.enum(SITE_TOOL_ICONS),
        sortOrder: z.number().int(),
    })

export const siteLinkResponseSchemas = {
    about: createSiteLinkResponseSchema('about'),
    tools: createSiteLinkResponseSchema('tools'),
}

export const adminSiteLinkResponseSchemas = {
    about: siteLinkResponseSchemas.about.extend({ isHide: z.boolean() }),
    tools: siteLinkResponseSchemas.tools.extend({ isHide: z.boolean() }),
}

const createSiteLinkInputSchema = (section: SiteLinkSection) =>
    z.object({
        id: z.number().int().positive().nullable(),
        label: z.string().trim().min(1).max(SITE_LINK_LABEL_MAX_LENGTH),
        href: z
            .string()
            .trim()
            .max(SITE_LINK_HREF_MAX_LENGTH)
            .pipe(z.url({ protocol: SITE_LINK_HREF_PROTOCOL[section] }))
            .refine(hasMailtoAddress),
        icon: z.enum(SITE_TOOL_ICONS),
        isHide: z.boolean(),
    })

export const siteLinkReplaceSchema = z.object({
    version: z.string().min(1).max(SITE_LINK_VERSION_MAX_LENGTH),
    about: z.array(createSiteLinkInputSchema('about')).max(SITE_LINK_SECTION_MAX_COUNT),
    tools: z.array(createSiteLinkInputSchema('tools')).max(SITE_LINK_SECTION_MAX_COUNT),
})

export type SiteLinkReplaceInput = z.infer<typeof siteLinkReplaceSchema>
