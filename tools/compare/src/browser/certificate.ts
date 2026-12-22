import { spawn } from 'bun'
import { mkdir } from 'node:fs/promises'
import { resolve } from 'node:path'
import { CACHE_DIR } from '../config'

const DIRECTORY = resolve(CACHE_DIR, 'browser')
const CERTIFICATE = resolve(DIRECTORY, 'gateway.crt')
const KEY = resolve(DIRECTORY, 'gateway.key')
const NAMES = [
    'gumyo.net',
    '*.gumyo.net',
    'github.com',
    'accounts.google.com',
    'accounts.spotify.com',
    'example.test',
    'www.google.com',
    'fonts.googleapis.com',
    'lh3.googleusercontent.com',
    '*.r2.cloudflarestorage.com',
]

/** Creates a certificate that only the processes of the test trust. It is never added to the system. */
export const createCertificate = async () => {
    await mkdir(DIRECTORY, { recursive: true })
    const child = spawn(
        [
            ...['openssl', 'req', '-x509', '-newkey', 'rsa:2048', '-nodes', '-days', '30', '-subj', '/CN=hub browser test'],
            ...['-addext', `subjectAltName=${NAMES.map((name) => `DNS:${name}`).join(',')}`],
            ...['-keyout', KEY, '-out', CERTIFICATE],
        ],
        { stdout: 'ignore', stderr: 'pipe' },
    )
    const [errors, exitCode] = await Promise.all([new Response(child.stderr).text(), child.exited])
    if (exitCode !== 0) throw new Error(`인증서를 만들지 못했습니다\n${errors}`)
    return { certificate: CERTIFICATE, key: KEY }
}
