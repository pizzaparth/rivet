import { useMemo, useState } from 'react'
import raw from './data/functions.json'
import { temperCss } from './temper.js'

const functions = raw.map(([name, at, complexity, churn, lines, callers], id) => ({
  id, name, at, complexity, churn, lines, callers,
  risk: Math.sqrt((complexity * churn) / 4200),
}))

const W = 760
const H = 460
const PAD = { left: 40, right: 16, top: 16, bottom: 40 }
const MAX_COMPLEXITY = 23
const MAX_CHURN = 520

// Commits run from 5 to 476, so a log scale keeps the quiet files readable.
const x = (churn) =>
  PAD.left + (Math.log(Math.max(churn, 4) / 4) / Math.log(MAX_CHURN / 4)) * (W - PAD.left - PAD.right)
const y = (complexity) => H - PAD.bottom - (complexity / MAX_COMPLEXITY) * (H - PAD.top - PAD.bottom)
const churnAt = (px) =>
  Math.round(4 * Math.exp(((px - PAD.left) / (W - PAD.left - PAD.right)) * Math.log(MAX_CHURN / 4)))

/** Functions with the same numbers would hide each other, so nudge them apart. */
const nudge = (id, k) => (((id * k) % 17) / 17 - 0.5) * 13

export default function Explorer() {
  const [complexity, setComplexity] = useState(8)
  const [churn, setChurn] = useState(60)
  const [hover, setHover] = useState(null)
  const found = useMemo(
    () => functions
      .filter((f) => f.complexity > complexity && f.churn > churn)
      .sort((a, b) => b.complexity - a.complexity || b.churn - a.churn),
    [complexity, churn],
  )
  const hits = new Set(found.map((f) => f.id))

  function drag(event) {
    if (event.type === 'pointermove' && !event.buttons) return
    const box = event.currentTarget.getBoundingClientRect()
    const px = ((event.clientX - box.left) / box.width) * W
    const py = ((event.clientY - box.top) / box.height) * H
    const level = ((H - PAD.bottom - py) / (H - PAD.top - PAD.bottom)) * MAX_COMPLEXITY
    setComplexity(Math.min(21, Math.max(0, Math.round(level))))
    setChurn(Math.min(450, Math.max(4, churnAt(px))))
  }

  return (
    <section className="explorer wrap">
      <h2>Ask a question. Get names and line numbers.</h2>
      <p className="lede">
        CodeDNA is Rivet's query language, and it reads like a sentence. Each dot here is one of
        the {functions.length} functions in Flask. Drag across the chart to change the question.
      </p>

      <p className="query" aria-live="polite">
        functions where complexity &gt; <b>{complexity}</b> and churn &gt; <b>{churn}</b>
      </p>

      <div className="bench">
        <div className="plot">
          <svg
            viewBox={`0 0 ${W} ${H}`}
            role="img"
            aria-label={`Scatter chart of functions by commits and complexity. ${found.length} match the question.`}
            onPointerDown={(e) => { e.currentTarget.setPointerCapture(e.pointerId); drag(e) }}
            onPointerMove={drag}
          >
            <rect className="zone" x={x(churn)} y={PAD.top} width={W - PAD.right - x(churn)} height={y(complexity) - PAD.top} />
            {[5, 10, 15, 20].map((v) => (
              <text key={v} x={PAD.left - 12} y={y(v) + 4} textAnchor="end">{v}</text>
            ))}
            {[5, 20, 100].map((v) => (
              <text key={v} x={x(v)} y={H - 18} textAnchor="middle">{v}</text>
            ))}
            <text x={PAD.left + 8} y={PAD.top + 14}>Complexity</text>
            <text x={W - PAD.right} y={H - 18} textAnchor="end">Commits</text>
            {functions.map((f) => (
              <circle
                key={f.id}
                cx={x(f.churn) + nudge(f.id, 7)}
                cy={y(f.complexity) + nudge(f.id, 5) * 0.7}
                r={2.2 + Math.sqrt(f.lines) * 0.42}
                fill={hits.has(f.id) ? temperCss(0.25 + f.risk * 0.75) : '#9aa2ae'}
                opacity={hits.has(f.id) ? 0.95 : 0.34}
                stroke={hover === f.id ? '#15181d' : 'none'}
                strokeWidth="2"
              >
                <title>{`${f.name}, complexity ${f.complexity}, ${f.churn} commits`}</title>
              </circle>
            ))}
            <line className="guide" x1={PAD.left} x2={W - PAD.right} y1={y(complexity)} y2={y(complexity)} />
            <line className="guide" x1={x(churn)} x2={x(churn)} y1={PAD.top} y2={H - PAD.bottom} />
            <circle className="handle" cx={x(churn)} cy={y(complexity)} r="9" />
          </svg>
          <div className="sliders">
            <label>
              Complexity above
              <input type="range" min="0" max="21" value={complexity} onChange={(e) => setComplexity(+e.target.value)} />
            </label>
            <label>
              Commits above
              <input type="range" min="4" max="450" value={churn} onChange={(e) => setChurn(+e.target.value)} />
            </label>
          </div>
        </div>

        <div className="found">
          <p className="count"><b>{found.length}</b> {found.length === 1 ? 'function' : 'functions'}</p>
          <ol>
            {found.slice(0, 7).map((f) => (
              <li key={f.id} onPointerEnter={() => setHover(f.id)} onPointerLeave={() => setHover(null)}>
                <span className="chip" style={{ background: temperCss(0.25 + f.risk * 0.75) }} />
                <span className="who">{f.name}<small>{f.at}</small></span>
                <span className="much">{f.complexity}</span>
              </li>
            ))}
          </ol>
          {found.length > 7 && <p className="rest">and {found.length - 7} more</p>}
          {found.length === 0 && <p className="rest">Nothing is that tangled and that busy. Lower one of the limits.</p>}
        </div>
      </div>
    </section>
  )
}
