import { ContactShadows, Environment, Html, Lightformer } from '@react-three/drei'
import { Canvas, useFrame, useThree } from '@react-three/fiber'
import { useReducedMotion } from 'motion/react'
import { useEffect, useMemo, useRef, useState } from 'react'
import * as THREE from 'three'
import { clusters, COUNT, dependents, GLOBALS, imports, PIECE, pieces, RADIUS, riskiest, SMALL, steel } from './layout.js'
import { FLOW } from './liquid.js'

const { clamp, damp, lerp, smoothstep } = THREE.MathUtils

const CENTRE = new THREE.Vector3(0, 1.95, 0)
const Y = new THREE.Vector3(0, 1, 0)
const LEVEL = new THREE.Quaternion()
const BLUE = steel(0.97)
const PALE = new THREE.Color('#aab1bc')

/** Camera for each beat of the story: position, target, and where the scene sits on screen. */
const SHOTS = [
  { at: [-4.6, 4.4, 12.4], to: [0, 1.75, 0], x: 0.245, y: 0 },
  { at: [1.5, 3.2, 12.8], to: [0, 1.9, 0], x: 0.205, y: 0 },
  { at: [-3.2, 2.4, 12.2], to: [0, 1.9, 0], x: 0.205, y: 0 },
  { at: [2.6, 6.6, 12.2], to: [0, 0.95, 0], x: 0.2, y: 0 },
  { at: [-1.6, 2.6, 13], to: [0, 1.75, 0], x: 0.205, y: 0 },
]

function shotAt(s) {
  const i = Math.min(SHOTS.length - 2, Math.floor(s))
  const t = smoothstep(s - i, 0.05, 0.95)
  const [a, b] = [SHOTS[i], SHOTS[i + 1]]
  const mix = (key) => a[key].map((v, k) => lerp(v, b[key][k], t))
  return { at: mix('at'), to: mix('to'), x: lerp(a.x, b.x, t), y: lerp(a.y, b.y, t) }
}

/** Sharp opening, then a slow pull back together. Returns 0 while closed. */
function burst(time, every = 6.5) {
  const t = (((time % every) + every) % every) / every
  return t < 0.12 ? smoothstep(t, 0, 0.12) : 1 - smoothstep(t, 0.16, 0.52)
}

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
const hubGeometry = new THREE.SphereGeometry(1, 28, 20)
const hubMetal = new THREE.MeshStandardMaterial({ color: '#59616e', metalness: 1, roughness: 0.2, envMapIntensity: 1.3 })

const molten = () => new THREE.ShaderMaterial({
  uniforms: { time: { value: 0 } },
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
    varying vec3 at;
    varying vec3 facing;
    varying vec3 eye;
    ${FLOW}
    void main() {
      float h = height(at.xy * 1.5 + at.z * 0.9, time * 0.8);
      vec3 c = steel(h, vec3(1.0, 0.86, 0.5), vec3(1.0, 0.5, 0.16), vec3(0.8, 0.2, 0.42), vec3(0.32, 0.3, 0.95));
      float edge = 1.0 - max(dot(normalize(facing), normalize(eye)), 0.0);
      c = mix(c, vec3(1.0, 0.93, 0.76), pow(1.0 - edge, 3.0) * 0.4);
      gl_FragColor = vec4(c, 1.0);
    }`,
})

/** Imports are threads. The curve is worked out on the graphics card, so 95 of them cost little. */
const threadGeometry = (() => {
  const tube = new THREE.CylinderGeometry(1, 1, 1, 7, 44, true).translate(0, 0.5, 0)
  const geometry = new THREE.InstancedBufferGeometry()
  geometry.index = tube.index
  geometry.setAttribute('position', tube.attributes.position)
  for (const [name, size] of [['start', 3], ['end', 3], ['look', 4]]) {
    geometry.setAttribute(name, new THREE.InstancedBufferAttribute(new Float32Array(imports.length * size), size))
  }
  geometry.instanceCount = imports.length
  return geometry
})()

const threadMaterial = () => new THREE.ShaderMaterial({
  uniforms: { time: { value: 0 }, centre: { value: CENTRE } },
  vertexShader: /* glsl */ `
    attribute vec3 start;
    attribute vec3 end;
    attribute vec4 look; // thickness, how far it has grown, its own offset, focus
    uniform vec3 centre;
    varying float along;
    varying float light;
    varying vec4 style;
    vec3 curve(float t) {
      vec3 middle = (start + end) * 0.5;
      vec3 out_ = middle - centre;
      middle += normalize(out_ + vec3(0.0, 0.35, 0.001)) * distance(start, end) * 0.34;
      return mix(mix(start, middle, t), mix(middle, end, t), t);
    }
    void main() {
      float t = position.y * look.y;
      vec3 here = curve(t);
      vec3 ahead = normalize(curve(t + 0.01) - curve(t - 0.01) + vec3(1e-5));
      vec3 side = normalize(cross(ahead, vec3(0.13, 0.97, 0.21)));
      vec3 up = cross(side, ahead);
      vec3 normal_ = side * position.x + up * position.z;
      along = t;
      style = look;
      light = normalize(normalMatrix * normal_).y;
      gl_Position = projectionMatrix * modelViewMatrix * vec4(here + normal_ * look.x, 1.0);
    }`,
  fragmentShader: /* glsl */ `
    uniform float time;
    varying float along;
    varying float light;
    varying vec4 style;
    void main() {
      // Molten pulses run from the file that asks to the file it needs.
      float beat = fract(along * 1.1 - time * 0.42 + style.z);
      float pulse = smoothstep(0.62, 0.96, beat) * (1.0 - smoothstep(0.96, 1.0, beat));
      vec3 cold = mix(vec3(0.2, 0.23, 0.29), vec3(0.23, 0.35, 0.84), style.w);
      vec3 c = mix(cold, vec3(0.86, 0.25, 0.3), smoothstep(0.05, 0.5, pulse));
      c = mix(c, vec3(1.0, 0.62, 0.2), smoothstep(0.45, 0.95, pulse));
      gl_FragColor = vec4(c * (0.82 + 0.26 * light) + max(light, 0.0) * 0.08, 1.0);
    }`,
})

/** Three large clusters that stay well apart, so their labels do too. */
const LABELLED = (() => {
  const [first, ...rest] = [...clusters].sort((a, b) => b.count - a.count).slice(0, 9)
  const chosen = [first]
  while (chosen.length < 3) {
    const room = (c) => Math.min(...chosen.map((o) => Math.abs(o.home.y - c.home.y) * 2 + o.home.distanceTo(c.home)))
    rest.sort((a, b) => room(b) - room(a))
    chosen.push(rest.shift())
  }
  return chosen.map((c) => c.id)
})()

/** Shapes the pieces take: the ball, the clusters, and the mountain. */
const BALL = 0, CLUSTERS = 1, MOUNTAIN = 2
const SHAPES = [BALL, CLUSTERS, CLUSTERS, MOUNTAIN, CLUSTERS]

function Pieces({ progress, compact, frame }) {
  const still = useReducedMotion()
  const { camera, size } = useThree()
  const mesh = useRef()
  const hubs = useRef()
  const core = useRef()
  const threads = useRef()
  const tags = useRef({})
  const beat = useRef(0)
  const [act, setAct] = useState(0)
  const [hovered, setHovered] = useState(null)
  const lava = useMemo(molten, [])
  const thread = useMemo(threadMaterial, [])
  const m = useMemo(() => {
    const pose = () => ({ place: new THREE.Vector3(), turn: new THREE.Quaternion(), size: new THREE.Vector3() })
    return {
      out: new Float32Array(COUNT), speed: new Float32Array(COUNT), born: 0, turn: 0,
      ray: new THREE.Raycaster(), ball: new THREE.Sphere(CENTRE, RADIUS + 0.75), hit: new THREE.Vector3(),
      test: new THREE.Sphere(), spin: new THREE.Quaternion(), tilt: new THREE.Quaternion(), own: new THREE.Quaternion(),
      normal: new THREE.Vector3(), a: pose(), b: pose(), matrix: new THREE.Matrix4(), color: new THREE.Color(),
      gap: new THREE.Vector3(), axis: new THREE.Vector3(),
      where: clusters.map(() => new THREE.Vector3()), open: new Float32Array(clusters.length), hover: null,
    }
  }, [])

  useFrame((state, rawDelta) => {
    const delta = Math.min(rawDelta, 1 / 30)
    const target = progress.get() * (SHOTS.length - 1)
    beat.current = still ? target : damp(beat.current, target, 4.5, delta)
    const s = beat.current
    const now = Math.round(s)
    if (now !== act) setAct(now)

    m.born += delta
    m.turn += delta * 0.16
    const time = still ? 0 : m.born
    lava.uniforms.time.value = still ? 2 : time
    thread.uniforms.time.value = time
    m.spin.setFromAxisAngle(Y, still ? 0.4 : m.turn)

    // Narrow screens stand further back and keep the scene in the upper half.
    const shot = shotAt(s)
    const back = compact ? lerp(2.05, 1.82, clamp(s, 0, 1)) : clamp(1.75 / (size.width / size.height), 0.95, 1.5)
    const drift = still ? 0 : 1
    camera.position.set(
      shot.at[0] * back + state.pointer.x * 0.5 * drift,
      shot.at[1] * back - state.pointer.y * 0.35 * drift,
      shot.at[2] * back,
    )
    camera.lookAt(...shot.to)
    const x = compact ? 0 : shot.x
    const y = compact ? lerp(0.03, -0.17, clamp(s, 0, 1)) : shot.y
    camera.setViewOffset(size.width, size.height, -x * size.width, -y * size.height, size.width, size.height)
    camera.updateMatrixWorld()

    const moved = !still && !compact && (state.pointer.x !== 0 || state.pointer.y !== 0)
    m.ray.setFromCamera(state.pointer, camera)

    // ---- where each file's cluster is ----
    const pull = smoothstep(s, 3.55, 4)
    const yank = still ? 0.5 : burst(time, 4.2)
    const orbit = s * 0.75 + (still ? 0 : time * 0.05)
    const gathered = smoothstep(s, 0.3, 0.9) * (1 - smoothstep(s, 2.15, 2.6)) + smoothstep(s, 3.4, 3.9)
    let over = null
    let closest = Infinity
    clusters.forEach((cluster, i) => {
      const at = m.where[i].copy(cluster.home).applyAxisAngle(Y, orbit)
      if (compact) at.set(at.x * 0.8, at.y, at.z * 0.8)
      if (!still) at.y += Math.sin(time * 0.8 + i * 1.9) * 0.05
      if (i === GLOBALS) {
        at.lerp(m.gap.set(0, -1.45 - yank * 0.5, 1.5 + yank * 0.4), pull)
      } else if (dependents.has(i)) {
        // Files that lean on globals.py get dragged after it, each a moment later.
        const late = still ? 0.5 : burst(time - 0.1 - (i % 6) * 0.04, 4.2)
        m.gap.subVectors(m.where[GLOBALS], CENTRE).sub(at)
        at.addScaledVector(m.gap, pull * (0.04 + late * 0.24))
        m.open[i] = pull * late
      } else {
        at.y += pull * (at.y < -1 ? 0.75 : 0.1)
      }
      at.add(CENTRE)
      if (moved && gathered > 0.9) {
        m.test.set(at, cluster.radius + 0.14)
        const hit = m.ray.ray.intersectSphere(m.test, m.hit)
        const near = hit ? hit.distanceTo(camera.position) : Infinity
        if (near < closest) { closest = near; over = i }
      }
    })
    if (over !== m.hover) { m.hover = over; setHovered(over) }
    clusters.forEach((cluster, i) => {
      const grown = gathered * (i === GLOBALS ? 1 - pull : 1) * cluster.radius * 0.93
      m.matrix.compose(m.where[i], LEVEL, m.a.size.setScalar(Math.max(0.0001, grown)))
      hubs.current.setMatrixAt(i, m.matrix)
    })
    hubs.current.visible = gathered > 0.01
    hubs.current.instanceMatrix.needsUpdate = true

    // ---- the pieces ----
    const from = Math.min(SHAPES.length - 2, Math.floor(s))
    const inside = s - from
    const touched = moved && s < 0.3 && m.ray.ray.intersectSphere(m.ball, m.hit)
    if (touched) m.hit.sub(CENTRE).normalize()
    const open = still ? 0.12 : m.born < 2.6 ? 0 : burst(m.born - 2.6)

    function shape(which, piece, i, pose) {
      if (which === BALL) {
        const came = still ? 1 : clamp((m.born - piece.wait * 0.6) / 0.95, 0, 1)
        const far = (1 - came) ** 3 * 4.5
        const grow = smoothstep(came, 0, 0.25)
        m.normal.copy(piece.normal).applyQuaternion(m.spin)
        pose.place.copy(m.normal).multiplyScalar(RADIUS + m.out[i] + far).add(CENTRE)
        m.tilt.setFromAxisAngle(piece.axis, Math.max(0, m.out[i]) * 0.9 + far * 0.7)
        pose.turn.copy(m.spin).multiply(piece.facing).multiply(m.tilt)
        pose.size.set(PIECE * grow, piece.tall * grow, PIECE * grow)
      } else if (which === CLUSTERS) {
        const { cluster } = piece
        m.own.setFromAxisAngle(Y, (still ? 0 : time * 0.35) * (cluster.id % 2 ? 1 : -1) + cluster.id)
        m.normal.copy(piece.local).applyQuaternion(m.own)
        pose.place.copy(m.normal).multiplyScalar(cluster.radius + Math.max(-0.02, m.out[i])).add(m.where[cluster.id])
        m.tilt.setFromAxisAngle(piece.axis, Math.max(0, m.out[i]) * 1.2)
        pose.turn.copy(m.own).multiply(piece.localFacing).multiply(m.tilt)
        const vanish = cluster.id === GLOBALS ? 1 - pull : 1
        pose.size.set(PIECE * SMALL, piece.tall * 0.55, PIECE * SMALL).multiplyScalar(Math.max(0.0001, vanish))
      } else {
        // The riskiest functions stand in the middle. Slow waves run down the slopes.
        const [cx, cz] = piece.cell
        const away = Math.hypot(cx, cz)
        const wave = still ? 0 : Math.sin(away * 2.6 - time * 1.9) * (0.05 + piece.heat * 0.13)
        const tall = Math.max(0.12, 0.2 + piece.heat ** 1.7 * 2.7 + wave)
        const angle = orbit * 0.6 + (still ? 0 : time * 0.06)
        pose.place.set(cx * Math.cos(angle) + cz * Math.sin(angle), tall / 2 - 0.35, cz * Math.cos(angle) - cx * Math.sin(angle))
        pose.turn.setFromAxisAngle(Y, angle)
        pose.size.set(PIECE, tall, PIECE)
      }
    }

    for (let i = 0; i < COUNT; i++) {
      const piece = pieces[i]
      const { cluster } = piece

      // Each piece hangs on a spring, so it overshoots a little and snaps back.
      let away = 0
      if (s < 0.6) {
        away = open * (0.26 + piece.wait * 0.62)
        if (!still) away += 0.035 * Math.sin(time * 1.6 + piece.normal.y * 5 + piece.normal.x * 4)
        if (touched) {
          m.normal.copy(piece.normal).applyQuaternion(m.spin)
          away += 1.25 * smoothstep(m.normal.dot(m.hit), 0.8, 1) * (0.6 + piece.wait * 0.6)
        }
      } else {
        if (m.hover === cluster.id) away += 0.16 + piece.wait * 0.16
        away += m.open[cluster.id] * (0.05 + piece.wait * 0.2)
      }
      m.speed[i] += ((away - m.out[i]) * 95 - m.speed[i] * 11) * delta
      m.out[i] += m.speed[i] * delta

      const t = smoothstep(inside, 0.1 + piece.wait * 0.32, 0.58 + piece.wait * 0.32)
      const [first, second] = [SHAPES[from], SHAPES[from + 1]]
      let pose = m.a
      if (t <= 0 || first === second) shape(first, piece, i, m.a)
      else if (t >= 1) shape(second, piece, i, m.a)
      else {
        shape(first, piece, i, m.a)
        shape(second, piece, i, m.b)
        const mid = Math.sin(Math.PI * t)
        pose.place.lerp(m.b.place, t)
        // On the way over, pieces swirl round the middle like filings round a magnet.
        m.gap.copy(pose.place).sub(CENTRE)
        m.gap.applyAxisAngle(Y, mid * (1.1 + piece.wait * 0.9))
        m.gap.multiplyScalar(1 + mid * (0.12 + piece.wait * 0.5))
        pose.place.copy(m.gap).add(CENTRE)
        pose.turn.slerp(m.b.turn, t).multiply(m.tilt.setFromAxisAngle(piece.axis, mid * 2.4))
        pose.size.lerp(m.b.size, t)
      }
      mesh.current.setMatrixAt(i, m.matrix.compose(pose.place, pose.turn, pose.size))

      m.color.copy(piece.color)
      if (pull > 0) m.color.lerp(dependents.has(cluster.id) ? BLUE : PALE, pull)
      mesh.current.setColorAt(i, m.color)
    }
    mesh.current.instanceMatrix.needsUpdate = true
    mesh.current.instanceColor.needsUpdate = true

    // ---- the molten core, which comes back as globals.py ----
    const heart = (RADIUS * 0.83 + open * 0.1) * (1 - smoothstep(s, 0.08, 0.5)) * (still ? 1 : smoothstep(m.born, 0, 0.4))
    const again = pull * (0.36 + yank * 0.05)
    core.current.position.copy(again > 0 ? m.where[GLOBALS] : CENTRE)
    core.current.scale.setScalar(Math.max(0.0001, heart, again))
    core.current.visible = heart > 0.001 || again > 0.001

    // ---- the imports ----
    const linked = smoothstep(s, 1.15, 1.85) * (1 - smoothstep(s, 2.05, 2.4))
    const { start, end, look } = threadGeometry.attributes
    imports.forEach(([a, b], k) => {
      const mine = b === GLOBALS
      const early = clamp(linked * 1.8 - (k / imports.length) * 0.8, 0, 1)
      const grown = Math.max(early, mine ? pull : 0)
      start.setXYZ(k, ...m.where[a])
      end.setXYZ(k, ...m.where[b])
      look.setXYZW(k, grown > 0.001 ? (mine ? lerp(0.013, 0.028, pull) : 0.013) : 0, grown, (k * 0.618) % 1, mine ? pull : 0)
    })
    start.needsUpdate = end.needsUpdate = look.needsUpdate = true
    threads.current.visible = linked > 0.001 || pull > 0.001

    // ---- labels ride along with what they name ----
    for (const [key, node] of Object.entries(tags.current)) {
      if (!node) continue
      if (key === 'peak') node.position.set(0, 2.75, 0)
      else node.position.copy(m.where[key]).y += (+key === GLOBALS && pull > 0.5 ? -0.74 : clusters[key].radius + 0.22)
    }
  })

  const labels = new Map()
  if (act === 1) for (const i of LABELLED) labels.set(i, `${clusters[i].count} functions`)
  if (act === 3) labels.set('peak', `complexity ${riskiest.complexity}, ${riskiest.commits} commits`)
  if (act === 4) labels.set(GLOBALS, `${clusters[GLOBALS].lines} lines`)
  if (hovered !== null && !labels.has(hovered)) {
    labels.set(hovered, `${clusters[hovered].lines} lines, ${clusters[hovered].commits} commits`)
  }

  return (
    <>
      <instancedMesh ref={mesh} args={[plate, metal, COUNT]} frustumCulled={false} raycast={() => null} />
      <instancedMesh ref={hubs} args={[hubGeometry, hubMetal, clusters.length]} frustumCulled={false} raycast={() => null} />
      <mesh ref={core} position={CENTRE} material={lava} raycast={() => null}>
        <sphereGeometry args={[1, 64, 48]} />
      </mesh>
      <mesh ref={threads} geometry={threadGeometry} material={thread} frustumCulled={false} raycast={() => null} />
      {[...labels].map(([key, note]) => (
        <group key={key} ref={(node) => { if (node) tags.current[key] = node; else delete tags.current[key] }}>
          <Html portal={frame} center zIndexRange={[4, 0]} className="tag-anchor">
            <span className="tag">
              <strong>{key === 'peak' ? riskiest.name : clusters[key].name}</strong>
              {!compact && note}
            </span>
          </Html>
        </group>
      ))}
      {!still && <pointLight position={CENTRE} color="#ffb066" intensity={3} distance={5} />}
      <directionalLight position={[-6, 1, 7]} intensity={1.1} />
      <ContactShadows position={[0, -0.75, 0]} scale={20} far={4.5} blur={2.6} opacity={0.5} resolution={compact ? 256 : 512} color="#2b3140" />
      {/* A photo studio: big soft boxes give metal its long highlights. */}
      <Environment resolution={256} frames={1}>
        <color attach="background" args={['#878f9b']} />
        <Lightformer intensity={3.2} position={[0, 6, 0]} rotation-x={Math.PI / 2} scale={[10, 3, 1]} />
        <Lightformer intensity={2.4} position={[0, 5, -7]} scale={[12, 2.4, 1]} />
        <Lightformer intensity={2.8} position={[-7, 3, 1]} rotation-y={Math.PI / 2} scale={[8, 1.4, 1]} />
        <Lightformer intensity={1.4} position={[7, 2, 2]} rotation-y={-Math.PI / 2} scale={[7, 3, 1]} color="#fff3df" />
        <Lightformer intensity={0.5} color="#20242c" position={[0, -5, 0]} rotation-x={-Math.PI / 2} scale={[14, 14, 1]} />
      </Environment>
    </>
  )
}

export default function Scene({ progress }) {
  const frame = useRef()
  const [seen, setSeen] = useState(true)
  const [compact, setCompact] = useState(() => window.innerWidth < 820)

  useEffect(() => {
    // Stop drawing once the story has scrolled away.
    const observer = new IntersectionObserver(([entry]) => setSeen(entry.isIntersecting))
    observer.observe(frame.current)
    const resize = () => setCompact(window.innerWidth < 820)
    window.addEventListener('resize', resize)
    return () => { observer.disconnect(); window.removeEventListener('resize', resize) }
  }, [])

  return (
    <div className="scene" ref={frame} aria-hidden="true">
      <Canvas
        dpr={[1, compact ? 1.5 : 1.75]}
        camera={{ fov: 27, near: 0.1, far: 80 }}
        frameloop={seen ? 'always' : 'never'}
        gl={{ antialias: true, alpha: true, powerPreference: 'high-performance' }}
        eventSource={document.getElementById('root')}
        eventPrefix="client"
      >
        <Pieces progress={progress} compact={compact} frame={frame} />
      </Canvas>
    </div>
  )
}
