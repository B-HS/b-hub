const FACE = "@font-face { font-family: 'Test'; font-style: normal; font-weight: 100 900; font-display: swap; src: local('Arial'); }"

/** Stands in for the style sheets that `next/font/google` downloads while building. */
module.exports = Object.fromEntries(
    ['Noto+Sans+KR:wght@100..900', 'Geist:wght@100..900'].map((family) => [`https://fonts.googleapis.com/css2?family=${family}&display=swap`, FACE]),
)
