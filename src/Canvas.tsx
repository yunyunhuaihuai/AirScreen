import { useState, useRef, useLayoutEffect, type PointerEvent } from 'react'
import { Move, Wifi, Radio, Monitor } from 'lucide-react'
import { bounds, snap, type Box, type Layout, type Action } from './layout'
import Scenery from './Scenery'
type Kind = 'laptop' | 'desktop' | 'phone' | 'tablet'
function Device({ kind, panel = 0 }: { kind: Kind; panel?: number }) {
  return (
    <div className={'machine ' + kind}>
      <div className="glass">
        <Scenery panel={panel} />
      </div>
      <i className="camera" />
      {kind === 'laptop' && (
        <svg className="base" viewBox="0 0 380 17" preserveAspectRatio="none">
          <defs>
            <linearGradient id="metal">
              <stop stopColor="#838e9e" />
              <stop offset=".02" stopColor="#e4e8f0" />
              <stop offset=".08" stopColor="#adb7c7" />
              <stop offset=".49" stopColor="#e9eef5" />
              <stop offset=".94" stopColor="#adb6c6" />
              <stop offset=".985" stopColor="#eef3f8" />
              <stop offset="1" stopColor="#757e8b" />
            </linearGradient>
            <linearGradient id="bevel" x2="0" y2="1">
              <stop stopColor="#a0adbe" />
              <stop offset="1" stopColor="#596577" />
            </linearGradient>
          </defs>
          <path d="M0 6H380Q376 15 353 15H27Q4 15 0 6" fill="url(#bevel)" />
          <path d="M1 1H379L380 7H0Z" fill="url(#metal)" />
          <path d="M162 1H218Q217 5 212 5H168Q163 5 162 1" fill="#7f8a9c" />
        </svg>
      )}
      {kind === 'desktop' && <div className="stand" />}
    </div>
  )
}
function Idle({ waiting }: { waiting: boolean }) {
  return (
    <div className="idle-devices">
      <div className="idle-laptop">
        <Device kind="laptop" />
      </div>
      <div className="signal">
        <span />
        <span />
        <Wifi size={22} strokeWidth={1.9} />
        <span />
        <span />
      </div>
      <div className="unpaired">
        <div>
          <Radio size={32} strokeWidth={1.55} />
          <span>{waiting ? '等待连接' : '未连接'}</span>
        </div>
      </div>
    </div>
  )
}
type Drag = { id: number; x: number; y: number; box: Box; k: number; revision: string }
export default function Canvas({
  l,
  run,
  busy,
  waiting,
}: {
  l: Layout
  run: Action
  busy: boolean
  waiting: boolean
}) {
  const el = useRef<HTMLDivElement>(null)
  const [size, setSize] = useState([760, 290])
  const [preview, setPreview] = useState<Box>()
  const drag = useRef<Drag | undefined>(undefined)
  useLayoutEffect(() => {
    const ro = new ResizeObserver(([e]) => setSize([e.contentRect.width, e.contentRect.height]))
    ro.observe(el.current!)
    return () => ro.disconnect()
  }, [])
  useLayoutEffect(() => {
    drag.current = undefined
    setPreview(undefined)
  }, [l.revision])
  const v = l.mobile == null ? null : l.screens[l.mobile],
    p = l.primary == null ? null : l.screens[l.primary]
  const clone = l.mode === 'clone',
    can = !!v && l.mode === 'extend' && !busy
  const others = l.screens.filter((s) => s.key !== v?.key)
  const boxes: Box[] =
    clone && p && v
      ? [
          { ...p, x: 0, y: 0 },
          { ...v, x: p.width, y: 0 },
        ]
      : l.screens
  const labels = clone && p && v ? [p, v] : l.screens
  const active = boxes.length && v && p
  const visible = preview ? boxes.map((b, i) => (labels[i].mobile ? preview : b)) : boxes
  const all = active ? bounds(visible) : { x: 0, y: 0, width: 1, height: 1 }
  const k = Math.min(
    (size[0] - 114) / all.width,
    (size[1] - 61) / all.height,
    388 / Math.max(...boxes.map((b) => b.width), 1),
  )
  const transform = (b: Box) => {
    const width = b.width * k,
      height = b.height * k
    const x = (size[0] - all.width * k) / 2 + (b.x - all.x) * k,
      y = (size[1] - all.height * k) / 2 + (b.y - all.y) * k - 10
    return { width: width * 0.88, height: height * 0.88, left: x + 0.06 * width, top: y + 0.06 * height }
  }
  function move(e: PointerEvent) {
    const d = drag.current
    if (!d || e.pointerId !== d.id || !v) return
    const dx = e.clientX - d.x,
      dy = e.clientY - d.y
    if (Math.hypot(dx, dy) < 4) return
    const box = snap({ ...d.box, x: d.box.x + dx / d.k, y: d.box.y + dy / d.k }, others, 7 / d.k)
    setPreview(box)
  }
  function finish(e: PointerEvent) {
    if (!drag.current || drag.current.id !== e.pointerId) return
    if (preview && can && drag.current.revision === l.revision) void run('move', preview.x, preview.y)
    drag.current = undefined
    setPreview(undefined)
  }
  return (
    <div className={'stage ' + (preview ? 'dragging' : '')} ref={el}>
      {!active ? (
        <Idle waiting={waiting} />
      ) : (
        <>
          {labels.map((s, i) => {
            const mobile = s.key === v.key
            const kind = mobile
              ? Math.max(s.width / s.height, s.height / s.width) > 1.88
                ? 'phone'
                : 'tablet'
              : s.internal
                ? 'laptop'
                : 'desktop'
            const pos = transform(mobile && preview ? preview : boxes[i])
            // A projected edge can lie outside a tightly framed layout. Keep its handle visible.
            if (mobile && preview) {
              pos.left = Math.max(22, Math.min(size[0] - pos.width - 22, pos.left))
              pos.top = Math.max(12, Math.min(size[1] - pos.height - 37, pos.top))
            }
            return (
              <div
                key={s.key}
                style={pos}
                className={'unit ' + (mobile && can ? 'movable' : '')}
                title={
                  (mobile ? '虚拟显示器' : s.name || '内置显示器') +
                  ' · ' +
                  s.width +
                  ' × ' +
                  s.height +
                  ' · (' +
                  s.x +
                  ', ' +
                  s.y +
                  ')'
                }
                onPointerDown={(e) => {
                  if (!can || !mobile || e.button !== 0) return
                  e.currentTarget.setPointerCapture(e.pointerId)
                  drag.current = {
                    id: e.pointerId,
                    x: e.clientX,
                    y: e.clientY,
                    box: v,
                    k,
                    revision: l.revision,
                  }
                }}
                onPointerMove={move}
                onPointerUp={finish}
                onPointerCancel={() => {
                  drag.current = undefined
                  setPreview(undefined)
                }}
              >
                <Device kind={kind} panel={clone ? 0 : mobile ? 1 : s.internal ? 2 : 0} />
                <span className="device-tag">
                  {mobile ? can ? <Move size={12} /> : null : <Monitor size={12} />}
                  {mobile
                    ? preview
                      ? preview.x + ' , ' + preview.y
                      : '副屏'
                    : s.primary
                      ? '主屏'
                      : s.internal
                        ? '内置屏'
                        : '外接屏'}
                </span>
              </div>
            )
          })}
          {can && (
            <div className="drag-tip">
              <Move size={14} />
              {preview ? '松开以应用排列' : '拖动副屏调整位置'}
            </div>
          )}
        </>
      )}
    </div>
  )
}
