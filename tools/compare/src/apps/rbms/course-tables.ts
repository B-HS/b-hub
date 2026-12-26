type Row = Record<string, unknown>

/** The original calls an account a user. In the new hub that is somebody else. */
const convert = ({ user_id, ...row }: Row): Row => ({ ...row, account_id: user_id })

/** Where the results on courses and the dans are in the new hub. */
export const RBMS_COURSE_TABLES = {
    course_score: { convert },
    course_best: { convert },
    user_dan: { convert },
    user_dan_display: { convert },
}
