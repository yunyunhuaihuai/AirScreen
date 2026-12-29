import { useId } from 'react'
function random(seed: number) {
  return () => {
    seed = (Math.imul(seed, 1664525) + 1013904223) | 0
    return (seed >>> 0) / 4294967296
  }
}
const rnd = random(468)
// Piecewise mountain silhouettes share the same horizon across the desktop.
function ridge(knots: number[], rough: number, tree = false) {
  let path = 'M0 440 '
  for (let x = 0; x <= 1600; x += 2) {
    const t = (x / 1600) * (knots.length - 1),
      i = Math.floor(t)
    const level = knots[i] + ((knots[i + 1] ?? knots[i]) - knots[i]) * (t - i)
    const y = Math.round(
      level +
        rough * (Math.sin(x * 0.072) + Math.sin(x * 0.031) + 0.48 * Math.sin(x * 0.24) + rnd() - 0.5),
    )
    path += 'L' + x + ' ' + y
    if (tree && level < 424) path += 'l1 -' + Math.round(3 + 18 * rnd()) + ' '
  }
  return path + 'V441Z'
}
const mountains = [
  ridge(
    [
      216, 265, 204, 246, 295, 272, 201, 244, 184, 242, 231, 296, 281, 326, 295, 232, 195, 253, 292, 234,
      190,
    ],
    4,
  ),
  ridge(
    [
      240, 214, 275, 253, 329, 291, 268, 229, 280, 306, 265, 302, 335, 369, 332, 321, 262, 289, 236, 302,
      297,
    ],
    4,
  ),
  ridge(
    [
      305, 237, 312, 286, 324, 344, 311, 358, 365, 328, 349, 373, 394, 373, 338, 275, 318, 262, 263, 306,
      326,
    ],
    3,
  ),
  ridge(
    [234, 311, 276, 320, 348, 371, 340, 367, 423, 426, 405, 380, 351, 322, 321, 294, 224],
    2.8,
    true,
  ),
  ridge([323, 266, 331, 385, 352, 398, 422, 440, 448, 466, 438, 396, 382, 366, 310, 271], 2.3, true),
]
const ripples = Array.from({ length: 80 }, () => [
  rnd() * 1600,
  445 + rnd() * 195,
  4 + rnd() * 85,
  0.08 + rnd() * 0.29,
])
export default function Scenery({ panel = 0 }: { panel?: number }) {
  const id = useId().replaceAll(':', '')
  const ref = (n: string) => 'url(#' + id + n + ')'
  const stops = (colors: string[]) =>
    colors.map((color, i) => <stop key={i} offset={i / (colors.length - 1)} stopColor={color} />)
  return (
    <svg
      aria-hidden
      viewBox={panel === 0 ? '436 0 1120 640' : panel === 1 ? '0 0 860 640' : '660 0 940 640'}
      preserveAspectRatio="xMidYMid slice"
      width="100%"
      height="100%"
    >
      <defs>
        <linearGradient id={id + 'sky'} x2="0" y2="1">
          {stops(['#548bea', '#91caff', '#c6e4ff', '#ffe8d1', '#ffd9a9'])}
        </linearGradient>
        <linearGradient id={id + 'lake'} x2="0" y2="1">
          {stops(['#ade6ff', '#72c4fc', '#347fd1'])}
        </linearGradient>
        <radialGradient id={id + 'glow'}>
          <stop stopColor="#fff4cd" />
          <stop offset="1" stopColor="#ffdeb2" stopOpacity="0" />
        </radialGradient>
        {['#94bff0', '#709fe0', '#467fc6', '#225ea4', '#0c376d'].map((c, i) => (
          <linearGradient key={i} id={id + 'r' + i} x2="0" y2="1">
            {stops([c, ['#d9e4fb', '#b9d8f8', '#91c1fc', '#528dd8', '#1c579d'][i]])}
          </linearGradient>
        ))}
        <g id={id + 'land'}>
          {mountains.map((d, i) => (
            <path key={i} d={d} fill={ref('r' + i)} />
          ))}
        </g>
      </defs>
      <rect width="1600" height="450" fill={ref('sky')} />
      <ellipse cx="1160" cy="275" rx="500" ry="285" fill={ref('glow')} />
      <circle cx="1156" cy="248" r="46" fill="#fffbe5" />
      <g fill="#fff" opacity=".45">
        <path d="M380 142l280 -19 44 -9 135 -5 -125 14 -43 8zM1100 168l214 -15 46 -13 138 -5 -128 19 -34 7zM192 199l224 -9 37 -7 106 -1 -141 14z" />
      </g>
      <use href={'#' + id + 'land'} />
      <rect y="440" width="1600" height="210" fill={ref('lake')} />
      <use href={'#' + id + 'land'} transform="translate(0 752) scale(1 -.71)" opacity=".55" />
      <ellipse cx="1156" cy="449" rx="176" ry="48" fill={ref('glow')} opacity=".49" />
      {ripples.map(([x, y, w, o], i) => (
        <rect key={i} {...{ x, y, width: w }} height="1.8" fill="#def7ff" opacity={o} />
      ))}
      <path
        d="M0 482Q76 429 258 460Q337 473 409 491L677 563L780 578H535L611 600L338 650H0ZM1600 458L1474 482L1424 503L1262 528L1435 532L1368 553L1600 607Z"
        fill="#133e77"
      />
      <path
        fill="#0a2952"
        d="M0 508L421 527L644 615L840 652H0ZM1600 497L1420 572L1496 579L1323 658H1600Z"
      />
      <g fill="none" stroke="#20487e" strokeLinecap="round" strokeWidth="3">
        <path d="M910 145q12 -3 20 8 5 -13 20 -16M862 173q8 -1 13 6 5 -9 12 -10M966 169q7 -2 11 4 2 -6 10 -9" />
      </g>
    </svg>
  )
}
