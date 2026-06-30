import { ReactLenis } from 'lenis/react'
import 'lenis/dist/lenis.css'
import { AnimatePresence, motion, useReducedMotion, useScroll, useTransform } from 'motion/react'
import { Component, lazy, Suspense, useRef, useState } from 'react'
import { COMMANDS } from './commands.js'
import Explorer from './Explorer.jsx'
import { dependents } from './files.js'
import Liquid from './Liquid.jsx'

const Scene = lazy(() => import('./Scene.jsx'))

const REPO = 'https://github.com/pizzaparth/rivet'
const INSTALL = `cargo install --git ${REPO}`

/** Without WebGL the story still reads well, just without the 3D scene. */
class Optional extends Component {
  state = { failed: false }
  static getDerivedStateFromError() {
    return { failed: true }
  }
  render() {
    return this.state.failed ? null : this.props.children
  }
}

function Copy({ text }) {
  const [label, setLabel] = useState('Copy')
  async function copy() {
    try {
      await navigator.clipboard.writeText(text)
      setLabel('Copied')
    } catch {
      setLabel('Select it')
    }
    setTimeout(() => setLabel('Copy'), 1600)
  }
  return (
    <div className="copy">
      <code>{text}</code>
      <button type="button" onClick={copy} aria-label={`Copy: ${text}`}>{label}</button>
    </div>
  )
}

function Story() {
  const ref = useRef(null)
  const { scrollYProgress } = useScroll({ target: ref, offset: ['start start', 'end end'] })
  return (
    <section className="story" ref={ref}>
      <div className="stage">
        <Optional><Suspense fallback={null}><Scene progress={scrollYProgress} /></Suspense></Optional>
      </div>
      <div className="beats">
        <div className="beat hero">
          <h1>See what holds your code together</h1>
          <div className="start">
            <p>Rivet takes a codebase apart and shows you how the pieces fit. It runs on your computer, and your code stays there.</p>
            <Copy text={INSTALL} />
          </div>
        </div>
        <div className="beat">
          <div className="say">
            <h2>Every file is a part</h2>
            <p>That ball was Flask, the Python web framework, with one piece for each of its 389 functions. Now they gather by file. Each cluster is one of 24 files, and longer pieces are more complicated functions.</p>
          </div>
        </div>
        <div className="beat">
          <div className="say">
            <h2>Every import joins two of them</h2>
            <p>Rivet follows 95 imports between these 24 files, then does the same for every call between functions. You see which parts touch, and which only seem to.</p>
          </div>
        </div>
        <div className="beat">
          <div className="say">
            <h2>Heat shows where it hurts</h2>
            <p>Steel turns straw, bronze, purple, then blue as it gets hotter. Here every function is ranked, and the blue peak is complicated code that changes all the time. Fix that first.</p>
            <div className="scale" aria-hidden="true"><span>Calm</span><i /><span>Risky</span></div>
          </div>
        </div>
        <div className="beat">
          <div className="say">
            <h2>Pull one part and see what moves</h2>
            <p><code>globals.py</code> is 77 lines long, and {dependents.size} other files lean on it. Find that out before you edit it, not after.</p>
          </div>
        </div>
      </div>
    </section>
  )
}

function Dashboard() {
  const ref = useRef(null)
  const still = useReducedMotion()
  const { scrollYProgress } = useScroll({ target: ref, offset: ['start end', 'center center'] })
  const rotateX = useTransform(scrollYProgress, [0, 1], still ? [0, 0] : [38, 0])
  const scale = useTransform(scrollYProgress, [0, 1], still ? [1, 1] : [0.86, 1])
  return (
    <section className="band">
      <Liquid />
      <div className="wrap band-text">
        <h2>Open the whole map in your browser</h2>
        <p>Run <code>rivet serve</code> and walk through your own repository. Open a file to see how its functions call each other. Drag the date back to watch the project grow.</p>
      </div>
      <div className="screen" ref={ref}>
        <motion.img
          style={{ rotateX, scale }}
          src="./dashboard.jpg"
          width="1456"
          height="828"
          loading="lazy"
          alt="Rivet's dashboard: the Flask repository as a graph of connected files, with its busiest files listed beside it."
        />
      </div>
    </section>
  )
}

function Commands() {
  const [open, setOpen] = useState(0)
  const { command, output } = COMMANDS[open]
  const tabs = useRef([])
  function move(event) {
    const step = { ArrowDown: 1, ArrowRight: 1, ArrowUp: -1, ArrowLeft: -1 }[event.key]
    if (!step) return
    event.preventDefault()
    const next = (open + step + COMMANDS.length) % COMMANDS.length
    setOpen(next)
    tabs.current[next].focus()
  }
  return (
    <section className="commands wrap">
      <h2>Or stay in the terminal</h2>
      <div className="deck">
        <div role="tablist" aria-label="Commands" aria-orientation="vertical" onKeyDown={move}>
          {COMMANDS.map((c, i) => (
            <button
              key={c.name}
              ref={(node) => { tabs.current[i] = node }}
              role="tab"
              id={`tab-${c.name}`}
              aria-selected={i === open}
              aria-controls="output"
              tabIndex={i === open ? 0 : -1}
              onClick={() => setOpen(i)}
            >
              {i === open && <motion.span className="lit" layoutId="lit" transition={{ type: 'spring', stiffness: 420, damping: 36 }} />}
              <b>{c.name}</b>
              <span>{c.about}</span>
            </button>
          ))}
        </div>
        <div className="terminal" id="output" role="tabpanel" aria-labelledby={`tab-${COMMANDS[open].name}`} tabIndex={0}>
          <AnimatePresence mode="wait" initial={false}>
            <motion.pre key={command} initial={{ opacity: 0 }} animate={{ opacity: 1 }} exit={{ opacity: 0 }} transition={{ duration: 0.12 }}>
              <b>{command}</b>
              {output}
            </motion.pre>
          </AnimatePresence>
        </div>
      </div>
      <p className="fine">Real output from the Flask repository, with paths shortened. Rivet reads Python, JavaScript and TypeScript.</p>
    </section>
  )
}

export default function App() {
  const still = useReducedMotion()
  const page = (
    <>
      <header>
        <a className="mark" href="#top"><i aria-hidden="true" />Rivet</a>
        <a href={REPO}>GitHub</a>
      </header>
      <main id="top">
        <Story />
        <Explorer />
        <Dashboard />
        <Commands />
        <section className="install wrap" id="install">
          <h2>Take yours apart</h2>
          <Copy text={INSTALL} />
          <p>You need Rust and Git. Then run <code>rivet serve --open</code> inside any repository.</p>
        </section>
      </main>
      <footer className="wrap">
        <p>A hobby project by Parth Pancholi</p>
        <a href={REPO}>GitHub</a>
      </footer>
    </>
  )
  return still ? page : <ReactLenis root options={{ lerp: 0.05, wheelMultiplier: 0.6 }}>{page}</ReactLenis>
}
