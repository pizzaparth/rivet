import { ContactShadows, Environment, Html, Lightformer, RoundedBox } from '@react-three/drei'
import { Canvas, useFrame, useThree } from '@react-three/fiber'
import { useReducedMotion } from 'motion/react'
import { useEffect, useMemo, useRef, useState } from 'react'
import * as THREE from 'three'
import { blocks, dependents, GLOBALS, imports } from './layout.js'
import Shell from './Shell.jsx'
import { temper } from './temper.js'

const { damp, lerp, smoothstep, clamp } = THREE.MathUtils

const THICK = 0.4
const STEPS = 26 // pieces per import arc
const STEEL = new THREE.Color('#c3c9d2')
const DIM = new THREE.Color('#a4abb6')
const LEANING = new THREE.Color().setRGB(...temper(0.97).map((c) => c / 255), THREE.SRGBColorSpace)
const PULLED = new THREE.Color().setRGB(...temper(0.3).map((c) => c / 255), THREE.SRGBColorSpace)

const heatColors = blocks.map((b) =>
  new THREE.Color().setRGB(...temper(b.heat).map((c) => c / 255), THREE.SRGBColorSpace))

/** Camera for each beat of the story: position, target, and where the slab sits on screen. */
const SHOTS = [
  { at: [-4.6, 4.4, 12.4], to: [0, 1.75, 0], x: 0.245, y: 0.0 },
  { at: [10.6, 9.4, 13.0], to: [0, 0.5, 0], x: 0.19, y: 0.02 },
  { at: [-2.4, 9.6, 17.0], to: [0, 0.9, 0], x: 0.19, y: 0.03 },
  { at: [-8.6, 13.6, 11.6], to: [0, 0.4, 0], x: 0.19, y: 0.0 },
  { at: [6.6, 8.2, 16.4], to: [0, 1.1, 0], x: 0.19, y: 0.05 },
]

const HOTTEST = [...blocks].sort((a, b) => b.score - a.score).slice(0, 3).map((b) => b.id)

function shotAt(s) {
  const i = Math.min(SHOTS.length - 2, Math.floor(s))
  const t = smoothstep(s - i, 0.05, 0.95)
  const [a, b] = [SHOTS[i], SHOTS[i + 1]]
  const mix = (key) => a[key].map((v, k) => lerp(v, b[key][k], t))
  return { at: mix('at'), to: mix('to'), x: lerp(a.x, b.x, t), y: lerp(a.y, b.y, t) }
}

function Block({ block, groupRef, materialRef, onHover, children }) {
  const inset = Math.min(0.15, block.w * 0.2, block.d * 0.2)
  const corners = [[-1, -1], [1, -1], [-1, 1], [1, 1]]
  const size = Math.min(0.055, inset * 0.42)
  return (
    <group ref={groupRef}>
      <RoundedBox
        args={[block.w, THICK, block.d]}
        radius={Math.min(0.045, block.w * 0.2, block.d * 0.2)}
        smoothness={4}
        onPointerOver={(e) => { e.stopPropagation(); onHover(block.id) }}
        onPointerOut={() => onHover(null)}
      >
        <meshPhysicalMaterial
          ref={materialRef}
          color={STEEL}
          metalness={1}
          roughness={0.27}
          anisotropy={0.55}
          clearcoat={0.35}
          clearcoatRoughness={0.25}
        />
      </RoundedBox>
      {corners.map(([x, z]) => (
        <mesh
          key={`${x}${z}`}
          geometry={rivetGeometry}
          material={rivetMaterial}
          scale={size}
          position={[x * (block.w / 2 - inset), THICK / 2, z * (block.d / 2 - inset)]}
        />
      ))}
      {children}
    </group>
  )
}

// A rivet head is a shallow dome.
const rivetGeometry = new THREE.SphereGeometry(1, 20, 10, 0, Math.PI * 2, 0, Math.PI / 2).scale(1, 0.62, 1)
const rivetMaterial = new THREE.MeshStandardMaterial({ color: '#eef1f5', metalness: 1, roughness: 0.16 })
const rodGeometry = new THREE.CylinderGeometry(1, 1, 1, 6)
const rodMaterial = new THREE.MeshStandardMaterial({ color: '#ffffff', metalness: 0.9, roughness: 0.3 })

function Scene({ progress, compact, frame }) {
  const still = useReducedMotion()
  const { camera, size } = useThree()
  const groups = useRef([])
  const materials = useRef([])
  const rods = useRef()
  const world = useRef()
  const beat = useRef(0)
  const [hovered, setHovered] = useState(null)
  const [act, setAct] = useState(0)
  const tools = useMemo(() => ({
    a: new THREE.Vector3(), b: new THREE.Vector3(), p: new THREE.Vector3(), q: new THREE.Vector3(),
    up: new THREE.Vector3(0, 1, 0), dir: new THREE.Vector3(), color: new THREE.Color(),
    matrix: new THREE.Matrix4(), turn: new THREE.Quaternion(), scale: new THREE.Vector3(),
  }), [])

  useFrame((state, rawDelta) => {
    const delta = Math.min(rawDelta, 0.05)
    const target = progress.get() * (SHOTS.length - 1)
    beat.current = still ? target : damp(beat.current, target, 5.5, delta)
    const s = beat.current
    const now = Math.round(s)
    if (now !== act) setAct(now)

    const apart = smoothstep(s, 0.45, 1)
    const linked = smoothstep(s, 1.2, 2.0)
    // Blocks grow where the hero's pieces land. They arrive hot, cool down, and heat again later.
    const opening = 1 - smoothstep(s, 0.62, 1)
    const hot = Math.max(opening, smoothstep(s, 2.25, 2.95) * (1 - smoothstep(s, 3.1, 3.6)))
    const pull = smoothstep(s, 3.3, 3.95)
    const time = state.clock.elapsedTime

    blocks.forEach((block, i) => {
      const group = groups.current[i]
      const material = materials.current[i]
      if (!group || !material) return
      const landed = smoothstep(s, 0.36 + (i % 7) * 0.03, 0.7 + (i % 7) * 0.03)
      group.visible = landed > 0.001
      group.scale.setScalar(Math.max(0.001, landed))
      const leans = dependents.has(i)
      const isPulled = i === GLOBALS
      const spread = 1 + apart * 0.3
      const sway = still ? 0 : Math.sin(time * 0.7 + i * 1.7) * 0.03 * apart
      const raise = isPulled ? 1.7 : leans ? 0.5 : -0.35
      group.position.set(
        block.x * spread,
        apart * block.lift * 1.5 + sway + pull * raise + (hovered === i ? 0.1 : 0),
        block.z * spread,
      )
      group.rotation.x = pull * (leans ? 0.13 * Math.sign(block.z || 1) : 0)
      group.rotation.z = pull * (leans ? -0.13 * Math.sign(block.x || 1) : 0)
      tools.color.copy(STEEL).lerp(heatColors[i], hot)
      tools.color.lerp(isPulled ? PULLED : leans ? LEANING : DIM, pull)
      material.color.copy(tools.color)
    })

    // Imports are arcs of thin steel rod, drawn from the file that asks to the one it needs.
    let n = 0
    imports.forEach(([from, to], k) => {
      const mine = to === GLOBALS
      const start = groups.current[from]?.position
      const end = groups.current[to]?.position
      if (!start || !end) return
      const grown = clamp(linked * 1.9 - (k / imports.length) * 0.9, 0, 1)
      const thick = 0.0155 * (1 - hot) * (mine ? 1 + pull * 1.3 : 1 - pull)
      tools.a.copy(start).y += THICK / 2
      tools.b.copy(end).y += THICK / 2
      const rise = 0.35 + tools.a.distanceTo(tools.b) * 0.24
      const point = (t, out) => {
        out.lerpVectors(tools.a, tools.b, t)
        out.y += Math.sin(Math.PI * t) * rise
      }
      for (let j = 0; j < STEPS; j++) {
        point((j / STEPS) * grown, tools.p)
        point(((j + 1) / STEPS) * grown, tools.q)
        tools.dir.subVectors(tools.q, tools.p)
        const length = tools.dir.length()
        const visible = grown > 0.01 && thick > 0.0012 && length > 0.0001
        tools.turn.setFromUnitVectors(tools.up, visible ? tools.dir.divideScalar(length) : tools.up)
        tools.scale.set(thick, length * 1.04, thick)
        if (!visible) tools.scale.setScalar(0)
        tools.p.add(tools.q).multiplyScalar(0.5)
        rods.current.setMatrixAt(n, tools.matrix.compose(tools.p, tools.turn, tools.scale))
        tools.color.set('#6c7480')
        if (mine) tools.color.lerp(LEANING, pull)
        rods.current.setColorAt(n, tools.color)
        n++
      }
    })
    rods.current.instanceMatrix.needsUpdate = true
    if (rods.current.instanceColor) rods.current.instanceColor.needsUpdate = true

    // Narrow screens stand further back and keep the slab in the upper half.
    const shot = shotAt(s)
    const aspect = size.width / size.height
    const back = compact ? lerp(2.05, 1.95, clamp(s, 0, 1)) : clamp(1.75 / aspect, 0.95, 1.5)
    const drift = still ? 0 : 1
    camera.position.set(
      shot.at[0] * back + state.pointer.x * 0.5 * drift,
      shot.at[1] * back - state.pointer.y * 0.35 * drift,
      shot.at[2] * back,
    )
    camera.lookAt(...shot.to)
    const x = compact ? 0 : shot.x
    const y = compact ? lerp(0.03, -0.18, clamp(s, 0, 1)) : shot.y
    camera.setViewOffset(size.width, size.height, -x * size.width, -y * size.height, size.width, size.height)
  })

  const shown = new Set(act === 3 ? HOTTEST : act === 4 ? [GLOBALS] : [])
  if (hovered !== null && act > 0 && !compact) shown.add(hovered)

  return (
    <group ref={world}>
      <Shell beat={beat} still={still} compact={compact} />
      {blocks.map((block, i) => (
        <Block
          key={block.id}
          block={block}
          groupRef={(node) => { groups.current[i] = node }}
          materialRef={(node) => { materials.current[i] = node }}
          onHover={setHovered}
        >
          {shown.has(i) && (
            <Html portal={frame} position={[0, THICK / 2 + 0.06, 0]} center zIndexRange={[4, 0]} className="tag-anchor">
              <span className="tag">
                <strong>{block.name}</strong>
                {!compact && (act === 4 && i === GLOBALS
                  ? `${block.lines} lines`
                  : `complexity ${block.complexity}, ${block.commits} commits`)}
              </span>
            </Html>
          )}
        </Block>
      ))}
      <instancedMesh ref={rods} args={[rodGeometry, rodMaterial, imports.length * STEPS]} frustumCulled={false} />
      <ContactShadows position={[0, -0.75, 0]} scale={20} far={4.5} blur={2.6} opacity={0.5} resolution={compact ? 256 : 512} color="#2b3140" />
      <directionalLight position={[-6, 1, 7]} intensity={1.1} />
      {/* A photo studio: big soft boxes give brushed metal its long highlights. */}
      <Environment resolution={256} frames={1}>
        <color attach="background" args={['#878f9b']} />
        <Lightformer intensity={3.2} position={[0, 6, 0]} rotation-x={Math.PI / 2} scale={[10, 3, 1]} />
        <Lightformer intensity={2.4} position={[0, 5, -7]} scale={[12, 2.4, 1]} />
        <Lightformer intensity={2.8} position={[-7, 3, 1]} rotation-y={Math.PI / 2} scale={[8, 1.4, 1]} />
        <Lightformer intensity={1.4} position={[7, 2, 2]} rotation-y={-Math.PI / 2} scale={[7, 3, 1]} color="#fff3df" />
        <Lightformer intensity={0.5} color="#20242c" position={[0, -5, 0]} rotation-x={-Math.PI / 2} scale={[14, 14, 1]} />
      </Environment>
    </group>
  )
}

export default function Slab({ progress }) {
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
    <div className="slab" ref={frame} aria-hidden="true">
      <Canvas
        dpr={[1, compact ? 1.5 : 1.75]}
        camera={{ fov: 27, near: 0.1, far: 80 }}
        frameloop={seen ? 'always' : 'never'}
        gl={{ antialias: true, alpha: true, powerPreference: 'high-performance' }}
        eventSource={document.getElementById('root')}
        eventPrefix="client"
      >
        <Scene progress={progress} compact={compact} frame={frame} />
      </Canvas>
    </div>
  )
}
