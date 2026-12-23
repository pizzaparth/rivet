/**
 * Steel changes colour as it heats: straw, bronze, purple, then blue. Machinists read
 * the temperature from it. Here the same scale shows how risky a piece of code is.
 */
const STOPS = [
  [0, [196, 202, 210]],
  [0.22, [226, 196, 122]],
  [0.45, [190, 112, 52]],
  [0.7, [134, 50, 112]],
  [1, [58, 88, 214]],
]

export function temper(t) {
  const at = Math.min(1, Math.max(0, t))
  const i = Math.max(1, STOPS.findIndex(([stop]) => at <= stop))
  const [from, a] = STOPS[i - 1]
  const [to, b] = STOPS[i]
  const mix = (at - from) / (to - from)
  return a.map((c, k) => Math.round(c + (b[k] - c) * mix))
}

export const temperCss = (t) => `rgb(${temper(t).join(' ')})`
