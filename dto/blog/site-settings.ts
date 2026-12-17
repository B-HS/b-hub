import { z } from 'zod'
import { siteLinkReplaceSchema } from './site-link'

const SINGLE_LINE_TEXT_PATTERN = /^[^\p{Cc}\p{Zl}\p{Zp}]*$/u
const SITE_PROFILE_NAME_MAX_LENGTH = 100
const SITE_PROFILE_HANDLE_MAX_LENGTH = 50
const SITE_PROFILE_ROLE_LABEL_MAX_LENGTH = 100
const SITE_PROFILE_TAGLINE_MAX_LENGTH = 200
const SITE_PROFILE_LOG_BIO_MAX_LENGTH = 200
const SITE_PROFILE_LOCATION_MAX_LENGTH = 100

const createSingleLineTextSchema = ({ isRequired, maxLength }: { isRequired: boolean; maxLength: number }) =>
    z
        .string()
        .regex(SINGLE_LINE_TEXT_PATTERN)
        .trim()
        .min(isRequired ? 1 : 0)
        .max(maxLength)

export const siteProfileSchema = z.object({
    name: createSingleLineTextSchema({ isRequired: true, maxLength: SITE_PROFILE_NAME_MAX_LENGTH }),
    handle: createSingleLineTextSchema({ isRequired: true, maxLength: SITE_PROFILE_HANDLE_MAX_LENGTH }),
    roleLabel: createSingleLineTextSchema({ isRequired: true, maxLength: SITE_PROFILE_ROLE_LABEL_MAX_LENGTH }),
    tagline: createSingleLineTextSchema({ isRequired: true, maxLength: SITE_PROFILE_TAGLINE_MAX_LENGTH }),
    logBio: createSingleLineTextSchema({ isRequired: false, maxLength: SITE_PROFILE_LOG_BIO_MAX_LENGTH }),
    startedOn: z.iso.date().nullable(),
    location: createSingleLineTextSchema({ isRequired: false, maxLength: SITE_PROFILE_LOCATION_MAX_LENGTH }),
})

export const siteSettingsReplaceSchema = siteLinkReplaceSchema.extend({ profile: siteProfileSchema })

export type SiteProfile = z.infer<typeof siteProfileSchema>
export type SiteSettingsReplaceInput = z.infer<typeof siteSettingsReplaceSchema>
