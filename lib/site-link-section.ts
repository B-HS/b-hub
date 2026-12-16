export const SITE_LINK_SECTIONS = ['about', 'tools'] as const

export type SiteLinkSection = (typeof SITE_LINK_SECTIONS)[number]
