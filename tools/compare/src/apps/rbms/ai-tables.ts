type Row = Record<string, unknown>

/** The original calls an account a user. In the new hub that is somebody else. */
const convert = ({ user_id, updated_by, ...row }: Row): Row => ({
    ...row,
    ...(user_id === undefined ? {} : { account_id: user_id }),
    ...(updated_by === undefined ? {} : { updated_by_account_id: updated_by }),
})

/** Where the keys, the limits and the answers of AI services are in the new hub. */
export const RBMS_AI_TABLES = {
    ai_credential: { convert },
    ai_usage: { convert },
    ai_inflight: { convert },
    ai_result: { convert },
    ai_setting: { convert },
    ai_user_setting: { convert },
}
