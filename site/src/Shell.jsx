import { useFrame } from '@react-three/fiber'
import { useMemo, useRef } from 'react'
import * as THREE from 'three'
import functions from './data/functions.json'
import { blocks } from './layout.js'
import { FLOW } from './liquid.js'
import { temper } from './temper.js'

const { clamp, lerp, smoothstep } = THREE.MathUtils

const RADIUS = 1.62
const CENTRE = new THREE.Vector3(0, 1.95, 0)
const COUNT = functions.length
const Y = new THREE.Vector3(0, 1, 0)

/** Steady pseudo-random numbers, so every visit builds the same shell. */
const chance = (i, salt) => {
  const x = Math.sin(i * 127.1 + salt * 311.7) * 43758.5453
  return x - Math.floor(x)
}

/**
 * One piece per function in Flask. Functions from one file sit together on the shell,
 * and more complicated functions stand taller.
 */
const pieces = (() => {
  const spots = functions.map((_, i) => {
    const y = 1 - (2 * (i + 0.5)) / COUNT
    const turn = i * Math.PI * (3 - Math.sqrt(5))
    const r = Math.sqrt(1 - y * y)
    return new THREE.Vector3(Math.cos(turn) * r, y, Math.sin(turn) * r)
  })
  const byFile = Map.groupBy
    ? Map.groupBy(functions, (f) => f[1].replace(/:\d+$/, ''))
    : functions.reduce((m, f) => {
      const key = f[1].replace(/:\d+$/, '')
      return m.set(key, [...(m.get(key) ?? []), f])
    }, new Map())
  // Ranking keeps the colours spread out: the calmest third stays plain steel.
  const ranked = functions.map((f) => f[2] * f[3]).sort((a, b) => a - b)
  const heatOf = (score) => Math.max(0, ranked.findIndex((r) => r >= score) / COUNT - 0.32) / 0.68
  const out = []
  for (const [file, members] of [...byFile].sort((a, b) => b[1].length - a[1].length)) {
    const block = blocks.find((b) => b.name === file) ?? blocks[0]
    const seed = spots[0].clone()
    spots.sort((a, b) => a.distanceToSquared(seed) - b.distanceToSquared(seed))
    const mine = spots.splice(0, members.length)
    members.forEach(([, , complexity, commits], k) => {
      const i = out.length
      const normal = mine[k]
      out.push({
        normal,
        block,
        tall: 0.2 + Math.min(1, complexity / 16) ** 0.8 * 0.75,
        facing: new THREE.Quaternion().setFromUnitVectors(Y, normal)
          .multiply(new THREE.Quaternion().setFromAxisAngle(Y, chance(i, 1) * 0.3)),
        axis: new THREE.Vector3(chance(i, 2) - 0.5, chance(i, 3) - 0.5, chance(i, 4) - 0.5).normalize(),
        // Where the piece lands inside its file's block.
        land: [(chance(i, 5) - 0.5) * 0.8, (chance(i, 6) - 0.5) * 0.8],
        wait: chance(i, 7),
        color: new THREE.Color().setRGB(
          ...temper(heatOf(complexity * commits) ** 1.25).map((c) => c / 255),
          THREE.SRGBColorSpace,
        ),
      })
    })
  }
  return out
})()

/** A hexagonal bolt head with chamfered edges, one unit tall and centred. */
const plate = (() => {
  const hexagon = new THREE.Shape(Array.from({ length: 6 }, (_, k) =>
    new THREE.Vector2(Math.cos((k * Math.PI) / 3), Math.sin((k * Math.PI) / 3)).multiplyScalar(0.86)))
  return new THREE.ExtrudeGeometry(hexagon, {
    depth: 0.76, bevelEnabled: true, bevelThickness: 0.12, bevelSize: 0.14, bevelSegments: 3,
  }).translate(0, 0, -0.38).rotateX(-Math.PI / 2)
})()
const metal = new THREE.MeshPhysicalMaterial({
  color: '#ffffff', metalness: 0.92, roughness: 0.24, clearcoat: 0.6, clearcoatRoughness: 0.18, envMapIntensity: 1.45,
})

const molten = () => new THREE.ShaderMaterial({
  uniforms: { time: { value: 0 }, glow: { value: 1 } },
  vertexShader: /* glsl */ `
    uniform float time;
    varying vec3 at;
    varying vec3 facing;
    varying vec3 eye;
    void main() {
      at = position;
      float swell = sin(position.x * 5.0 + time * 1.3) * sin(position.y * 4.0 - time) * sin(position.z * 4.5 + time * 0.8);
      vec4 place = modelViewMatrix * vec4(position * (1.0 + swell * 0.05), 1.0);
      facing = normalize(normalMatrix * normal);
      eye = normalize(-place.xyz);
      gl_Position = projectionMatrix * place;
    }`,
  fragmentShader: /* glsl */ `
    uniform float time;
    uniform float glow;
    varying vec3 at;
    varying vec3 facing;
    varying vec3 eye;
    ${FLOW}
    void main() {
      float h = height(at.xy * 1.5 + at.z * 0.9, time * 0.8);
      vec3 c = steel(h, vec3(1.0, 0.86, 0.5), vec3(1.0, 0.5, 0.16), vec3(0.8, 0.2, 0.42), vec3(0.32, 0.3, 0.95));
      float edge = 1.0 - max(dot(normalize(facing), normalize(eye)), 0.0);
      c = mix(c, vec3(1.0, 0.93, 0.76), pow(1.0 - edge, 3.0) * 0.4);
      gl_FragColor = vec4(c * glow, 1.0);
    }`,
})

/** Sharp opening, then a slow pull back together. Returns 0 while closed. */
function burst(time) {
  const t = (time % 6.5) / 6.5
  return t < 0.12 ? smoothstep(t, 0, 0.12) : (1 - smoothstep(t, 0.16, 0.52))
}

/** The ball in the hero. `beat` runs from 0 to 1 as its pieces fly down into the slab. */
export default function Shell({ beat, still, compact }) {
  const mesh = useRef()
  const core = useRef()
  const material = useMemo(molten, [])
  const motion = useMemo(() => ({
    out: new Float32Array(COUNT), speed: new Float32Array(COUNT), born: 0, turn: 0,
    ray: new THREE.Raycaster(), ball: new THREE.Sphere(CENTRE, RADIUS + 0.75), hit: new THREE.Vector3(),
    spin: new THREE.Quaternion(), tilt: new THREE.Quaternion(), turned: new THREE.Quaternion(),
    normal: new THREE.Vector3(), place: new THREE.Vector3(), goal: new THREE.Vector3(),
    size: new THREE.Vector3(), matrix: new THREE.Matrix4(), flat: new THREE.Quaternion(),
  }), [])

  useFrame((state, rawDelta) => {
    const m = motion
    const s = beat.current
    const here = s < 0.96
    mesh.current.visible = here
    core.current.visible = here && s < 0.6
    if (!here) return

    const delta = Math.min(rawDelta, 1 / 30)
    m.born += delta
    m.turn += delta * 0.16
    const time = still ? 0 : m.born
    material.uniforms.time.value = still ? 2 : time
    m.spin.setFromAxisAngle(Y, still ? 0.4 : m.turn)

    m.ray.setFromCamera(state.pointer, state.camera)
    const moved = state.pointer.x !== 0 || state.pointer.y !== 0
    const touched = !still && !compact && moved && s < 0.3 && m.ray.ray.intersectSphere(m.ball, m.hit)
    if (touched) m.hit.sub(CENTRE).normalize()
    const open = still ? 0.12 : m.born < 2.6 ? 0 : burst(m.born - 2.6)

    for (let i = 0; i < COUNT; i++) {
      const piece = pieces[i]
      m.normal.copy(piece.normal).applyQuaternion(m.spin)

      // Each piece hangs on a spring. The burst and the pointer pull it out, and it snaps back.
      let pull = open * (0.26 + piece.wait * 0.62)
      pull += still ? 0 : 0.035 * Math.sin(time * 1.6 + piece.normal.y * 5 + piece.normal.x * 4)
      if (touched) pull += 1.25 * smoothstep(m.normal.dot(m.hit), 0.8, 1) * (0.6 + piece.wait * 0.6)
      m.speed[i] += ((pull - m.out[i]) * 95 - m.speed[i] * 11) * delta
      m.out[i] += m.speed[i] * delta

      // On load, pieces rush in from all sides.
      const came = still ? 1 : clamp((m.born - piece.wait * 0.6) / 0.95, 0, 1)
      const far = (1 - came) ** 3 * 4.5
      const reach = RADIUS + m.out[i] + far
      m.place.copy(m.normal).multiplyScalar(reach).add(CENTRE)
      m.turned.copy(m.spin).multiply(piece.facing)
      m.tilt.setFromAxisAngle(piece.axis, Math.max(0, m.out[i]) * 0.9 + far * 0.7)
      m.turned.multiply(m.tilt)

      // Scrolling sends each piece down to the file it belongs to.
      const fall = smoothstep(s, 0.06 + piece.wait * 0.3, 0.55 + piece.wait * 0.3)
      const shrink = 1 - smoothstep(fall, 0.82, 1)
      if (fall > 0) {
        const { block } = piece
        m.goal.set(block.x + piece.land[0] * block.w, 0.1, block.z + piece.land[1] * block.d)
        m.place.lerp(m.goal, fall)
        m.place.y += Math.sin(Math.PI * fall) * 0.9
        m.turned.slerp(m.flat, fall)
      }
      const grow = shrink * smoothstep(came, 0, 0.25)
      m.size.set(0.163 * grow, piece.tall * lerp(1, 0.5, fall) * grow, 0.163 * grow)
      mesh.current.setMatrixAt(i, m.matrix.compose(m.place, m.turned, m.size))
      if (!mesh.current.userData.painted) mesh.current.setColorAt(i, piece.color)
    }
    mesh.current.instanceMatrix.needsUpdate = true
    if (!mesh.current.userData.painted) {
      mesh.current.instanceColor.needsUpdate = true
      mesh.current.userData.painted = true
    }
    core.current.scale.setScalar(Math.max(0.001, (1.34 + open * 0.1) * (1 - smoothstep(s, 0.08, 0.5)) * (still ? 1 : smoothstep(m.born, 0, 0.4))))
  })

  return (
    <>
      <instancedMesh ref={mesh} args={[plate, metal, COUNT]} frustumCulled={false} raycast={() => null} />
      <mesh ref={core} position={CENTRE} material={material} raycast={() => null}>
        <sphereGeometry args={[1, 64, 48]} />
      </mesh>
      {!still && <pointLight position={CENTRE} color="#ffb066" intensity={3} distance={5} />}
    </>
  )
}
