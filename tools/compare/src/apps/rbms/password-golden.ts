import { defineGolden } from '../../golden/types'

/** Made by `hashPassword` of the original. The passwords exist nowhere else. */
const HASHES = {
    'correct horse battery':
        'a2eaafe6ade17f05dfecaaf04c5fc32b:53df03b50b8d63578f641c1ab2eb7f0ed23f5729ada3fa47cb81207b60bc6319a6f1339b33d479f94c3354eeedc2a925fade9dedb609211385996094aa8c86b1',
    '비밀번호 1234':
        'eb913a4bcab5e96cec633a0273cc2605:9bf03f49ad94f934c3547fc652dbfddad6f37bc40359b268abb708e4729308f3a2051abb3e2188d901f949e28a1c8539a8f9ebd284da88d96218e6e8dc60b584',
    Ｐａｓｓ１２３４:
        '150ce6611efeada1cbcd9e2c33571290:b3bf5bc0a2d515d4abb0fde2f816d8311b96e4c061a335917f00966e773e33cffd342ef77b3dcd64fb18dc9de7ba64ff069d84907093b4334ec90241a1b44209',
    ﾊﾟｽﾜｰﾄﾞ:
        'db41c93461518bc27c1bb386bbedf04b:b593b0b4614ef7d2acf87b210ee235d6d4a58ea2b870a653d6ebe70c5962e783e8a21b0ffed16ded2678319446bc22d150b6fabc6ba054015ec370f5ab7e6bc8',
    'ﬁne①②③':
        '2b41e3997b8e5201e5a5ded1a49f8b99:472ac5b6557c87d3cd99aca08c86c9f44d4275182d51a8f7f401f69653c601bb6089bf6e8f365d671a68a82bb6fb94b85911369f6dfe7669addbb443268c43f2',
    éclair: 'a3feb92ff07ecf3c9427b85d3fcf92d0:0e3efc22ade599940b3574ae63d8d2ec3b988d06e628dc6431d80b09df2ca5f28e0f7cbce7df6cc053d2ed3bb9a98c2d68c3db61029c441455bef3162c49c54d',
}

/** Each is another way to write a password above, or a wrong one. */
const ATTEMPTS: [keyof typeof HASHES, string][] = [
    ...Object.keys(HASHES).map((password): [keyof typeof HASHES, string] => [password as keyof typeof HASHES, password]),
    ['correct horse battery', 'correct horse batterY'],
    ['비밀번호 1234', '비밀번호 1234'.normalize('NFD')],
    ['비밀번호 1234', '비밀번호 1234 '],
    ['Ｐａｓｓ１２３４', 'Pass1234'],
    ['ﾊﾟｽﾜｰﾄﾞ', 'パスワード'],
    ['ﬁne①②③', 'fine123'],
    ['e\u{301}clair', '\u{e9}clair'],
    ['e\u{301}clair', 'eclair'],
]

export const PASSWORD_GOLDEN = defineGolden({
    name: 'password',
    file: 'node_modules/@better-auth/utils/dist/password.node.mjs',
    inputs: () => ATTEMPTS.map(([known, password]) => ({ password, hash: HASHES[known] })),
    call: ({ verifyPassword }, { password, hash }) => verifyPassword?.(hash, password),
})
