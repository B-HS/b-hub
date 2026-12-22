import pixelmatch from 'pixelmatch'
import { PNG } from 'pngjs'

const COLOR_THRESHOLD = 0.1

/** Returns the share of pixels that look different, or 1 when the pictures have different sizes. */
export const comparePictures = (origin: Uint8Array, rust: Uint8Array) => {
    if (Buffer.compare(origin, rust) === 0) return 0
    const [left, right] = [PNG.sync.read(Buffer.from(origin)), PNG.sync.read(Buffer.from(rust))]
    if (left.width !== right.width || left.height !== right.height) return 1
    return pixelmatch(left.data, right.data, undefined, left.width, left.height, { threshold: COLOR_THRESHOLD }) / (left.width * left.height)
}
