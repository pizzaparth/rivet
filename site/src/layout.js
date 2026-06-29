import * as THREE from 'three'
import data from './data/files.json'
import functions from './data/functions.json'
import { temper } from './temper.js'

export { dependents, GLOBALS } from './files.js'

export const RADIUS = 1.62 // the ball in the hero
export const COUNT = functions.length
export const PIECE = 0.163 // half the width of one piece
const SMALL = 0.62 // pieces shrink a little once they leave the ball
const Y = new THREE.Vector3(0, 1, 0)

/** Steady pseudo-random numbers, so every visit builds the same scene. */
const chance = (i, salt) => {
  const x = Math.sin(i * 127.1 + salt * 311.7) * 43758.5453
  return x - Math.floor(x)
}

/** Even spots on a ball, by the golden angle. */
const onBall = (count) => Array.from({ length: count }, (_, i) => {
  const y = 1 - (2 * (i + 0.5)) / count
  const turn = i * Math.PI * (3 - Math.sqrt(5))
  const r = Math.sqrt(1 - y * y)
  return new THREE.Vector3(Math.cos(turn) * r, y, Math.sin(turn) * r)
})

/** The cells of a honeycomb, from the middle outwards. */
const honeycomb = (count, size) => {
  const cells = []
  for (let q = -14; q <= 14; q++) {
    for (let r = -14; r <= 14; r++) cells.push([size * 1.5 * q, size * Math.sqrt(3) * (r + q / 2)])
  }
  return cells.sort((a, b) => Math.hypot(...a) - Math.hypot(...b)).slice(0, count)
}

export const imports = data.imports

/** One cluster per file. Files that import each other drift closer together. */
export const clusters = (() => {
  const list = data.files.map((file, i) => {
    const count = functions.filter((f) => f[1].replace(/:\d+$/, '') === file.name).length
    return {
      ...file, id: i, count,
      radius: Math.max(0.15, RADIUS * SMALL * Math.sqrt(count / COUNT) * 1.04),
      home: onBall(data.files.length)[(i * 7) % data.files.length].clone().multiplyScalar(2),
    }
  })
  const gap = new THREE.Vector3()
  for (let round = 0; round < 500; round++) {
    for (const [a, b] of imports) {
      gap.subVectors(list[b].home, list[a].home)
      gap.multiplyScalar(((gap.length() - 1.5) / (gap.length() || 1)) * 0.006)
      list[a].home.add(gap)
      list[b].home.sub(gap)
    }
    for (const a of list) {
      for (const b of list) {
        if (a.id >= b.id) continue
        gap.subVectors(b.home, a.home)
        const room = a.radius + b.radius + 0.8
        const near = gap.length() || 0.01
        if (near > room) continue
        gap.multiplyScalar(((room - near) / near) * 0.5)
        a.home.sub(gap)
        b.home.add(gap)
      }
    }
  }
  const middle = list.reduce((sum, c) => sum.add(c.home), new THREE.Vector3()).divideScalar(list.length)
  for (const c of list) c.home.sub(middle)
  for (const [axis, reach] of [['x', 2.75], ['y', 2.15], ['z', 2.75]]) {
    const widest = Math.max(...list.map((c) => Math.abs(c.home[axis]) + c.radius))
    for (const c of list) c.home[axis] *= reach / widest
  }
  return list
})()

/**
 * One piece per function in Flask, with its place in each of the three shapes: the ball,
 * its file's cluster, and the mountain of all functions ranked by risk.
 */
export const pieces = (() => {
  // Ranking keeps the colours spread out: the calmest third stays plain steel.
  const ranked = functions.map((_, i) => i).sort((a, b) =>
    functions[b][2] * functions[b][3] - functions[a][2] * functions[a][3])
  const rank = new Map(ranked.map((f, at) => [f, at]))
  const cells = honeycomb(COUNT, PIECE * 1.06)
  const spots = onBall(COUNT)
  const out = []
  for (const cluster of [...clusters].sort((a, b) => b.count - a.count)) {
    if (!cluster.count) continue
    const seed = spots[0].clone()
    spots.sort((a, b) => a.distanceToSquared(seed) - b.distanceToSquared(seed))
    const mine = spots.splice(0, cluster.count)
    const around = onBall(cluster.count)
    functions.forEach(([name, place, complexity, commits], f) => {
      if (place.replace(/:\d+$/, '') !== cluster.name) return
      const i = out.length
      const at = rank.get(f)
      const heat = Math.max(0, 1 - at / COUNT - 0.32) / 0.68
      const normal = mine.pop()
      const local = around.pop()
      const twist = new THREE.Quaternion().setFromAxisAngle(Y, chance(i, 1) * 0.3)
      out.push({
        name, complexity, commits, cluster, normal, local, rank: at,
        heat: heat ** 1.25,
        facing: new THREE.Quaternion().setFromUnitVectors(Y, normal).multiply(twist),
        localFacing: new THREE.Quaternion().setFromUnitVectors(Y, local).multiply(twist),
        tall: 0.2 + Math.min(1, complexity / 16) ** 0.8 * 0.75,
        cell: cells[at],
        axis: new THREE.Vector3(chance(i, 2) - 0.5, chance(i, 3) - 0.5, chance(i, 4) - 0.5).normalize(),
        wait: chance(i, 7),
        color: steel(heat ** 1.25),
      })
    })
  }
  return out
})()

export function steel(t) {
  return new THREE.Color().setRGB(...temper(t).map((c) => c / 255), THREE.SRGBColorSpace)
}

export const riskiest = pieces.find((p) => p.rank === 0)
export { SMALL }
