import { useReducedMotion } from 'motion/react'
import { useEffect, useRef } from 'react'
import { FLOW } from './liquid.js'

const VERTEX = `#version 300 es
in vec2 spot;
void main() { gl_Position = vec4(spot, 0.0, 1.0); }`

const FRAGMENT = `#version 300 es
precision highp float;
uniform vec2 size;
uniform vec3 pointer; // x, y, strength
uniform float time;
out vec4 color;
${FLOW}
void main() {
  vec2 uv = gl_FragCoord.xy / size;
  float wide = max(size.x / size.y, 0.75);
  vec2 p = (uv - 0.5) * vec2(wide, 1.0) * 2.1;
  vec2 away = p - (pointer.xy - 0.5) * vec2(wide, 1.0) * 2.1;
  p += away * exp(-dot(away, away) * 5.0) * pointer.z * 0.9;

  float e = 0.012;
  float h = height(p, time);
  vec2 slope = vec2(height(p + vec2(e, 0.0), time) - h, height(p + vec2(0.0, e), time) - h) / e;
  vec3 normal = normalize(vec3(-slope * 0.55, 1.0));

  // Colour still travels from bronze to blue across the band, and the currents stir it.
  float heat = clamp(h * 0.62 + uv.x * 0.62 - 0.12, 0.0, 1.0);
  vec3 c = steel(heat, vec3(0.62, 0.38, 0.12), vec3(0.62, 0.27, 0.13), vec3(0.47, 0.13, 0.38), vec3(0.15, 0.25, 0.76));
  c *= 0.74 + 0.34 * normal.z;

  // Shine stays low behind the heading, so white text keeps its contrast.
  float calm = mix(1.0, 0.22, smoothstep(0.5, 0.78, uv.y));
  float shine = pow(max(dot(normal, normalize(vec3(-0.45, 0.6, 0.75))), 0.0), 26.0);
  float rim = pow(1.0 - normal.z, 2.0);
  c += (shine * vec3(1.0, 0.86, 0.68) * 0.62 + rim * vec3(0.35, 0.3, 0.6) * 0.4) * calm;
  // A little noise hides colour steps.
  c += (fract(sin(dot(gl_FragCoord.xy, vec2(12.9898, 78.233))) * 43758.5453) - 0.5) / 90.0;
  color = vec4(c, 1.0);
}`

function build(gl) {
  const program = gl.createProgram()
  for (const [type, source] of [[gl.VERTEX_SHADER, VERTEX], [gl.FRAGMENT_SHADER, FRAGMENT]]) {
    const shader = gl.createShader(type)
    gl.shaderSource(shader, source)
    gl.compileShader(shader)
    gl.attachShader(program, shader)
  }
  gl.linkProgram(program)
  if (!gl.getProgramParameter(program, gl.LINK_STATUS)) {
    console.error('Liquid shader failed:', gl.getProgramInfoLog(program))
    return null
  }
  gl.useProgram(program)
  gl.bindBuffer(gl.ARRAY_BUFFER, gl.createBuffer())
  gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([-1, -1, 3, -1, -1, 3]), gl.STATIC_DRAW)
  gl.enableVertexAttribArray(gl.getAttribLocation(program, 'spot'))
  gl.vertexAttribPointer(gl.getAttribLocation(program, 'spot'), 2, gl.FLOAT, false, 0, 0)
  return (name) => gl.getUniformLocation(program, name)
}

/** Flowing metal that parts around the pointer. The CSS gradient behind it is the fallback. */
export default function Liquid() {
  const ref = useRef(null)
  const still = useReducedMotion()

  useEffect(() => {
    const canvas = ref.current
    const parent = canvas.parentElement
    const gl = canvas.getContext('webgl2', { antialias: false, alpha: false })
    const uniform = gl && build(gl)
    if (!uniform) {
      canvas.hidden = true
      return
    }
    const at = { size: uniform('size'), pointer: uniform('pointer'), time: uniform('time') }
    const pointer = { x: 0.5, y: 0.5, power: 0 }
    const goal = { x: 0.5, y: 0.5, power: 0 }
    let frame = 0
    let time = 8
    let last = 0

    function draw(now) {
      const delta = Math.min(0.05, (now - last) / 1000)
      last = now
      time += delta * 0.42
      const ease = 1 - Math.exp(-delta * 5)
      for (const key of ['x', 'y', 'power']) pointer[key] += (goal[key] - pointer[key]) * ease
      gl.uniform2f(at.size, canvas.width, canvas.height)
      gl.uniform3f(at.pointer, pointer.x, pointer.y, pointer.power)
      gl.uniform1f(at.time, time)
      gl.drawArrays(gl.TRIANGLES, 0, 3)
      if (!still) frame = requestAnimationFrame(draw)
    }
    function resize() {
      // The pattern is soft, so half resolution looks the same and costs a quarter.
      canvas.width = Math.max(1, Math.round(parent.clientWidth / 2))
      canvas.height = Math.max(1, Math.round(parent.clientHeight / 2))
      gl.viewport(0, 0, canvas.width, canvas.height)
      if (still) draw(0)
    }
    function move(event) {
      const box = parent.getBoundingClientRect()
      goal.x = (event.clientX - box.left) / box.width
      goal.y = 1 - (event.clientY - box.top) / box.height
      goal.power = 1
    }
    const leave = () => { goal.power = 0 }

    const sizes = new ResizeObserver(resize)
    sizes.observe(parent)
    // Only flow while on screen.
    const views = new IntersectionObserver(([entry]) => {
      cancelAnimationFrame(frame)
      if (entry.isIntersecting) frame = requestAnimationFrame((now) => { last = now; draw(now) })
    })
    views.observe(parent)
    parent.addEventListener('pointermove', move)
    parent.addEventListener('pointerleave', leave)
    return () => {
      cancelAnimationFrame(frame)
      sizes.disconnect()
      views.disconnect()
      parent.removeEventListener('pointermove', move)
      parent.removeEventListener('pointerleave', leave)
    }
  }, [still])

  return <canvas ref={ref} className="liquid" aria-hidden="true" />
}
