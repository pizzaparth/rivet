import { hierarchy, treemap } from 'd3-hierarchy'
import data from './data/files.json'

const WIDTH = 6.6
const DEPTH = 4.6

const topScore = Math.max(...data.files.map((f) => f.score))
const topComplexity = Math.max(...data.files.map((f) => f.complexity))

export const GLOBALS = data.files.findIndex((f) => f.name === 'globals.py')
export const dependents = new Set(
  data.imports.filter(([, to]) => to === GLOBALS).map(([from]) => from),
)

/** Flask's own files, cut from one slab. Longer files get larger blocks. */
export const blocks = (() => {
  const root = hierarchy({ children: data.files.map((f, id) => ({ ...f, id })) })
    .sum((f) => (f.lines ? 70 + f.lines ** 0.86 : 0))
    .sort((a, b) => b.value - a.value)
  treemap().size([WIDTH, DEPTH]).padding(0.045)(root)
  return root.leaves()
    .map(({ data: file, x0, x1, y0, y1 }) => ({
      ...file,
      x: (x0 + x1) / 2 - WIDTH / 2,
      z: (y0 + y1) / 2 - DEPTH / 2,
      w: x1 - x0,
      d: y1 - y0,
      heat: Math.sqrt(file.score / topScore),
      lift: file.complexity / topComplexity,
    }))
    .sort((a, b) => a.id - b.id)
})()

export const imports = data.imports
