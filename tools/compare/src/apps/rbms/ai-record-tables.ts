type Row = Record<string, unknown>

/** The original calls an account a user. In the new hub that is somebody else. */
const convert = ({ user_id, ...row }: Row): Row => ({ ...row, account_id: user_id })

/** Where the goals, the practice folders and the answers of the AI services are in the new hub. */
export const RBMS_AI_RECORD_TABLES = Object.fromEntries(
    [
        ...['ai_goal', 'ai_practice_folder', 'ai_credential', 'ai_usage', 'ai_inflight', 'ai_result', 'ai_user_setting'],
        ...['play_profile', 'user_folder', 'training_chart'],
    ].map((table) => [table, { convert }]),
)
