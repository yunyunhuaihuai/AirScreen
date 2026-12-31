import { useEffect, useState, useRef } from 'react'
import { createRoot } from 'react-dom/client'
import { AnimatePresence, MotionConfig, motion } from 'motion/react'
import {
  Minus,
  X,
  Settings as Gear,
  Info,
  LoaderCircle,
  ShieldAlert,
  Link2,
} from 'lucide-react'
import { invoke } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'
import { getCurrentWindow } from '@tauri-apps/api/window'
import Settings from './Settings'
import Canvas from './Canvas'
import PairModal from './PairModal'
import { Controls } from './Controls'
import {
  status,
  type Action,
  type LegacyApolloInfo,
  type MigrationSummary,
  type Prefs,
  type Snapshot,
} from './layout'
import logo from '../design/mark.svg'
import './style.css'

type Boot = { prefs: Prefs; snapshot: Snapshot; conflict: string }

function App() {
  const [settings, open] = useState(false),
    [pairOpen, setPairOpen] = useState(false),
    [busy, setBusy] = useState(false),
    [dialog, ask] = useState(''),
    [pendingLegacy, setPendingLegacy] = useState<LegacyApolloInfo>(),
    [syncRev, setSyncRev] = useState(0)
  const [data, set] = useState<Snapshot>(),
    [p, prefs] = useState<Prefs>(),
    [conflict, setConflict] = useState('')
  const [note, text] = useState(''),
    timer = useRef(0)

  const notice = (s: string) => {
    window.clearTimeout(timer.current)
    text(s)
    timer.current = window.setTimeout(() => text(''), 5800)
  }

  useEffect(() => {
    const system = window.matchMedia('(prefers-color-scheme: dark)')
    const update = () =>
      (document.documentElement.dataset.theme =
        p?.theme === 'system' || !p ? (system.matches ? 'dark' : 'light') : p.theme)
    update()
    system.addEventListener('change', update)
    return () => system.removeEventListener('change', update)
  }, [p?.theme])

  useEffect(() => {
    const subscriptions = [
      listen<Snapshot>('snapshot', (e) => set(e.payload)),
      listen<string>('notice', (e) => notice(e.payload)),
      listen<string>('panel', (e) => {
        if (e.payload === 'pair') {
          open(false)
          setPairOpen(true)
        } else {
          setPairOpen(false)
          open(true)
          if (e.payload === 'restart') ask('restart')
        }
      }),
    ]
    Promise.all(subscriptions)
      .then(() => invoke<Boot>('boot'))
      .then((b) => {
        set(b.snapshot)
        prefs(b.prefs)
        setConflict(b.conflict)
        if (b.conflict) notice(b.conflict)
      })
      .catch(() => text('无法读取本机状态，请重新打开 AirScreen'))
    return () => {
      subscriptions.forEach((s) => s.then((f) => f()))
    }
  }, [])

  useEffect(() => {
    function escape(e: KeyboardEvent) {
      if (e.key === 'Escape') {
        if (dialog) ask('')
        else if (pairOpen) setPairOpen(false)
        else open(false)
      }
    }
    window.addEventListener('keydown', escape)
    return () => window.removeEventListener('keydown', escape)
  }, [dialog, pairOpen])

  const change = async (next: Prefs) => {
    try {
      await invoke('save', { prefs: next })
      prefs(next)
      if (next.shortcuts !== p?.shortcuts) setConflict('')
    } catch (e) {
      notice(String(e))
    }
  }

  const run: Action = async (cmd, x = 0, y = 0) => {
    if (busy || !data) return
    setBusy(true)
    try {
      const msg = await invoke<string>('act', { cmd, x, y, revision: data.layout.revision })
      if (msg) notice(msg)
      else if (cmd === 'restart') notice('内置串流核心已重启，请在 Moonlight 重新打开 Virtual Display')
    } catch (e) {
      notice(String(e))
    } finally {
      setBusy(false)
    }
  }

  async function runMigrate() {
    if (!pendingLegacy || busy) return
    setBusy(true)
    try {
      const res = await invoke<MigrationSummary>('legacy_migrate', {
        sourceDir: pendingLegacy.configDir,
      })
      setSyncRev((n) => n + 1)
      notice(
        `已导入 ${res.pairedCount} 台配对设备${res.adapterName ? '与显卡设置' : ''}，现有 Moonlight 可直接连接`,
      )
    } catch (e) {
      notice(String(e))
    } finally {
      setBusy(false)
    }
  }

  const state = data?.session.state || ''
  const hint = data?.session.hint
  const recover = dialog === 'recover'
  const migrate = dialog === 'migrate'
  const offerRestart = data?.session.offerRestart
  const offerClose = data?.session.offerCloseSession

  useEffect(() => {
    if (recover && !offerRestart) ask('')
  }, [recover, offerRestart])

  const openConfirm = (kind: string, legacy?: LegacyApolloInfo) => {
    if (legacy) setPendingLegacy(legacy)
    ask(kind)
  }

  return (
    <MotionConfig reducedMotion="user">
      <main onContextMenu={(e) => e.preventDefault()}>
        <header data-tauri-drag-region="">
          <div className="brand">
            <img src={logo} width="30" height="30" />
            AirScreen
          </div>
          {data?.host.running && (
            <button
              className="pair-trigger"
              disabled={busy || !data.host.authenticated}
              onClick={() => setPairOpen(true)}
              title="使用 Moonlight PIN 码配对新设备或管理已配对列表"
            >
              <Link2 size={14} />
              配对设备
            </button>
          )}
          <button
            className={'status ' + state}
            title={hint || '查看连接与核心设置'}
            onClick={() => open(true)}
          >
            {busy || state === 'connecting' ? (
              <LoaderCircle size={13} className="animate-spin" />
            ) : (
              <i />
            )}
            {status[state] || '正在检测'}
          </button>
          <button className="icon" aria-label="设置" onClick={() => open(true)}>
            <Gear size={19} />
          </button>
          <div className="divider" />
          <button
            className="icon win"
            aria-label="最小化到托盘"
            onClick={() => getCurrentWindow().minimize()}
          >
            <Minus size={18} />
          </button>
          <button
            className="icon win close"
            aria-label="关闭"
            onClick={() => getCurrentWindow().close()}
          >
            <X size={18} />
          </button>
        </header>
        {data && p && state ? (
          <>
            <Canvas l={data.layout} busy={busy} run={run} waiting={data.host.running} />
            {hint && (
              <div className="hint-bar">
                <Info size={15} />
                <span>{hint}</span>
                {offerClose && (
                  <button
                    className="recovery"
                    disabled={busy}
                    onClick={() => void run('close_session')}
                  >
                    {state === 'paused'
                      ? data.session.autoCloseInSec != null
                        ? '立即释放'
                        : '释放虚拟屏'
                      : '结束当前会话'}
                  </button>
                )}
                {offerRestart && (
                  <button
                    className="recovery"
                    disabled={busy}
                    onClick={() => ask('recover')}
                  >
                    重启核心…
                  </button>
                )}
              </div>
            )}
            <Controls
              data={data}
              busy={busy}
              run={run}
              start={() => void run('start')}
            />
            {pairOpen && data.host.running && (
              <PairModal
                host={data.host}
                close={() => setPairOpen(false)}
                notice={notice}
              />
            )}
            <AnimatePresence>
              {settings && (
                <Settings
                  p={p}
                  data={data}
                  change={change}
                  busy={busy}
                  close={() => open(false)}
                  run={run}
                  conflict={conflict}
                  notice={notice}
                  confirm={openConfirm}
                  openPair={() => setPairOpen(true)}
                  syncRev={syncRev}
                />
              )}
            </AnimatePresence>
          </>
        ) : (
          <div className="m-auto">
            <LoaderCircle className="animate-spin" />
          </div>
        )}
        {dialog && (
          <div className="overlay modal" onClick={() => ask('')}>
            <section role="alertdialog" aria-modal="true" onClick={(e) => e.stopPropagation()}>
              <h2>
                <ShieldAlert size={20} />
                {migrate
                  ? '导入旧版 Apollo 配置？'
                  : dialog === 'stop'
                    ? '停止串流核心？'
                    : '重启串流核心？'}
              </h2>
              <p>
                {migrate
                  ? '将从旧版目录复制证书、已配对设备、应用列表和显卡设置到 AirScreen 内部目录，并自动重设内部管理凭据。不会改动旧版目录。'
                  : recover
                    ? '可以先点击“结束当前会话”后在 Moonlight 重连。重启内置串流核心会断开所有串流并释放虚拟屏，请先保存工作。'
                    : '这会中断当前串流连接，虚拟显示器在会话结束后会被释放。'}
              </p>
              <div className="flex justify-end gap-2">
                <button className="secondary" autoFocus onClick={() => ask('')}>
                  取消
                </button>
                <button
                  className="primary"
                  onClick={() => {
                    ask('')
                    if (migrate) void runMigrate()
                    else if (!recover || offerRestart) void run(recover ? 'restart' : dialog)
                  }}
                >
                  {migrate ? '确认导入' : dialog === 'stop' ? '停止' : '重启'}
                </button>
              </div>
            </section>
          </div>
        )}
        <AnimatePresence>
          {note && (
            <motion.button
              key="notice"
              initial={{ opacity: 0, y: 5 }}
              animate={{ opacity: 1, y: 0 }}
              exit={{ opacity: 0 }}
              className="toast"
              onClick={() => text('')}
            >
              <Info size={16} />
              {note}
              <X size={14} />
            </motion.button>
          )}
        </AnimatePresence>
      </main>
    </MotionConfig>
  )
}

createRoot(document.getElementById('root')!).render(<App />)
