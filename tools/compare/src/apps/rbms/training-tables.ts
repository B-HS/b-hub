type Row = Record<string, unknown>

/** The original calls an account a user. In the new hub that is somebody else. */
const convert = ({ user_id, ...row }: Row): Row => ({ ...row, account_id: user_id })

/** Where the charts that were made for players, and the folder that they are put into, are in the new hub. */
export const RBMS_TRAINING_TABLES = {
    training_chart: { convert },
    training_folder: { convert },
}
