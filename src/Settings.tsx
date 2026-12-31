import { useEffect, useState, type ReactNode } from 'react'
import { invoke } from '@tauri-apps/api/core'
import { motion } from 'motion/react'
import * as Select from '@radix-ui/react-select'
import {
  X,
  Check,
  ChevronDown,
  Sun,
  Moon,
  MonitorCog,
  Settings2,
  Keyboard,
  Server,
  ScrollText,
  Info,
  Link2,
  ShieldCheck,
  Download,
  LoaderCircle,
} from 'lucide-react'
import type {
  Action,
  CoreConfig,
  DriverStatus,
  FirewallStatus,
  LegacyApolloInfo,
  PairedClient,
  Prefs,
  Snapshot,
} from './layout'

type Props = {
  data: Snapshot
  p: Prefs
  change: (p: Prefs) => Promise<void>
  close: () => void
  busy: boolean
  conflict: string
  run: Action
  confirm: (c: string, legacy?: LegacyApolloInfo) => void
  openPair: () => void
  syncRev: number
  notice: (s: string) => void
}

function Row({ name, children }: { name: string; children: ReactNode }) {
  return (
    <div className="setting-row">
      <span>{name}</span>
      {children}
    </div>
  )
}

const AUTO_ADAPTER = '__auto__'

export default function Settings({
  data,
  p,
  change,
  close,
  busy,
  conflict,
  run,
  confirm,
  openPair,
  syncRev,
  notice,
}: Props) {
  const { host: h, session } = data
  const [log, setLog] = useState<string[]>([])
  const [listening, listen] = useState(-1)
  const [cfg, setCfg] = useState<CoreConfig>()
  const [hostName, setHostName] = useState('')
  const [adapterName, setAdapterName] = useState(AUTO_ADAPTER)
  const [port, setPort] = useState('47989')
  const [streamAudio, setStreamAudio] = useState(true)
  const [savingCore, setSavingCore] = useState(false)
  const [driver, setDriver] = useState<DriverStatus>()
  const [installingDriver, setInstallingDriver] = useState(false)
  const [firewall, setFirewall] = useState<FirewallStatus>()
  const [allowingFw, setAllowingFw] = useState(false)
  const [legacy, setLegacy] = useState<LegacyApolloInfo | null>(null)
  const [clients, setClients] = useState<PairedClient[]>([])

  useEffect(() => {
    void invoke<CoreConfig>('core_get_config')
      .then((c) => {
        setCfg(c)
        setStreamAudio(c.streamAudio)
        setHostName(c.hostName)
        setAdapterName(c.adapterName || AUTO_ADAPTER)
        setPort(String(c.port))
      })
      .catch(() => {})
    void invoke<DriverStatus>('driver_status').then(setDriver).catch(() => {})
    void invoke<FirewallStatus>('firewall_status').then(setFirewall).catch(() => {})
    void invoke<LegacyApolloInfo | null>('legacy_detect').then(setLegacy).catch(() => {})
  }, [h.running, h.hostName, h.port, syncRev])

  useEffect(() => {
    if (h.running && h.authenticated) {
      void invoke<PairedClient[]>('core_clients').then(setClients).catch(() => setClients([]))
    } else {
      setClients([])
    }
  }, [h.running, h.authenticated, syncRev])

  async function saveCoreConfig() {
    const parsedPort = Number(port)
    if (!Number.isInteger(parsedPort) || parsedPort < 1024 || parsedPort > 65500) {
      notice('端口需为 1024 至 65500 之间的整数')
      return
    }
    setSavingCore(true)
    try {
      const restarted = await invoke<boolean>('core_save_config', {
        patch: {
          hostName: hostName.trim(),
          adapterName: adapterName === AUTO_ADAPTER ? '' : adapterName,
          port: parsedPort,
          streamAudio,
        },
      })
      notice(restarted ? '核心配置已保存并自动重启生效' : '核心配置已保存')
    } catch (e) {
      notice(String(e))
    } finally {
      setSavingCore(false)
    }
  }

  async function installDriver() {
    setInstallingDriver(true)
    try {
      const next = await invoke<DriverStatus>('driver_install')
      setDriver(next)
      notice('SudoVDA 虚拟屏驱动安装完成')
    } catch (e) {
      notice(String(e))
    } finally {
      setInstallingDriver(false)
    }
  }

  async function allowFirewall() {
    setAllowingFw(true)
    try {
      const next = await invoke<FirewallStatus>('firewall_allow')
      setFirewall(next)
      notice('已添加局域网防火墙放行规则')
    } catch (e) {
      notice(String(e))
    } finally {
      setAllowingFw(false)
    }
  }

  const toggles = {
    autoStart: '开机自启动',
    startMinimized: '启动时隐藏至托盘',
    minimizeToTray: '关闭窗口时隐藏至托盘',
  }

  const adapterOptions = Array.from(
    new Set([...(cfg?.adapters || []), ...(adapterName !== AUTO_ADAPTER ? [adapterName] : [])]),
  )

  return (
    <motion.div
      className="overlay"
      initial={{ opacity: 0 }}
      animate={{ opacity: 1 }}
      exit={{ opacity: 0 }}
      onClick={close}
    >
      <motion.aside
        role="dialog"
        aria-modal="true"
        aria-label="设置"
        initial={{ x: '100%' }}
        animate={{ x: 0 }}
        exit={{ x: '100%' }}
        transition={{ duration: 0.22, ease: 'easeOut' }}
        onClick={(e) => e.stopPropagation()}
      >
        <div className="panel-header">
          <h2>设置</h2>
          <button className="icon" onClick={close} aria-label="关闭设置">
            <X size={18} />
          </button>
        </div>
        <div className="scroll">
          <h3>
            <Server />
            串流核心 <small>{h.version && '内置 v' + h.version}</small>
          </h3>
          <section>
            <Row
              name={
                h.running ? '运行中（已自动托管）' : h.bundled ? '未运行' : '核心文件缺失'
              }
            >
              <div className="flex gap-2">
                {h.running ? (
                  <>
                    <button
                      className="secondary"
                      disabled={busy}
                      onClick={() => confirm('restart')}
                    >
                      重启
                    </button>
                    <button className="secondary" disabled={busy} onClick={() => confirm('stop')}>
                      停止
                    </button>
                  </>
                ) : (
                  <button
                    className="secondary"
                    disabled={!h.bundled || busy}
                    onClick={() => run('start')}
                  >
                    启动核心
                  </button>
                )}
              </div>
            </Row>
            {h.conflictError && <div className="explain error-text">{h.conflictError}</div>}
            <Row name="启动 AirScreen 时自动启动核心">
              <button
                className="switch"
                role="switch"
                aria-label="启动 AirScreen 时自动启动核心"
                aria-checked={p.autoStartCore}
                onClick={() => change({ ...p, autoStartCore: !p.autoStartCore })}
              >
                <span />
              </button>
            </Row>
            <Row name="暂停后自动释放虚拟屏">
              <Select.Root
                value={p.autoCloseOnPauseSec == null ? 'off' : String(p.autoCloseOnPauseSec)}
                onValueChange={(v) =>
                  void change({ ...p, autoCloseOnPauseSec: v === 'off' ? null : Number(v) })
                }
              >
                <Select.Trigger
                  className="field compact justify-between pause-select"
                  aria-label="暂停后自动释放虚拟屏"
                >
                  <Select.Value />
                  <Select.Icon>
                    <ChevronDown size={15} />
                  </Select.Icon>
                </Select.Trigger>
                <Select.Portal>
                  <Select.Content position="popper" sideOffset={4} className="options">
                    <Select.Viewport>
                      <Select.Item value="off">
                        <Select.ItemText>关闭</Select.ItemText>
                        <Select.ItemIndicator>
                          <Check size={14} />
                        </Select.ItemIndicator>
                      </Select.Item>
                      {[
                        ['0', '立即'],
                        ['10', '10 秒（默认）'],
                        ['30', '30 秒'],
                        ['60', '60 秒'],
                        ...(p.autoCloseOnPauseSec != null &&
                        ![0, 10, 30, 60].includes(p.autoCloseOnPauseSec)
                          ? [[String(p.autoCloseOnPauseSec), `${p.autoCloseOnPauseSec} 秒`]]
                          : []),
                      ].map(([val, label]) => (
                        <Select.Item key={val} value={val}>
                          <Select.ItemText>{label}</Select.ItemText>
                          <Select.ItemIndicator>
                            <Check size={14} />
                          </Select.ItemIndicator>
                        </Select.Item>
                      ))}
                    </Select.Viewport>
                  </Select.Content>
                </Select.Portal>
              </Select.Root>
            </Row>
            <div className="explain">
              {p.autoCloseOnPauseSec != null
                ? '断连后自动结束虚拟屏会话，让窗口和鼠标回到主屏。平板直接锁屏或断网时，核心会先等待约 10 秒心跳超时。'
                : '暂停时保留虚拟屏以便快速重连，可在界面提示条或托盘菜单手动释放。'}
            </div>
            {h.ips.length > 0 && (
              <Row name="局域网 IPv4">
                <span className="value">{h.ips.join(' / ')}</span>
              </Row>
            )}
            <div className="core-form">
              <div className="core-field">
                <label>主机显示名称</label>
                <input
                  value={hostName}
                  onChange={(e) => setHostName(e.target.value)}
                  placeholder="Moonlight 中显示的主机名"
                  aria-label="主机显示名称"
                />
              </div>
              <div className="core-field">
                <label>采集与虚拟屏显卡</label>
                <Select.Root value={adapterName} onValueChange={setAdapterName}>
                  <Select.Trigger
                    className="field compact w-full justify-between"
                    aria-label="采集与虚拟屏显卡"
                  >
                    <Select.Value placeholder="自动选择" />
                    <Select.Icon>
                      <ChevronDown size={15} />
                    </Select.Icon>
                  </Select.Trigger>
                  <Select.Portal>
                    <Select.Content position="popper" sideOffset={4} className="options">
                      <Select.Viewport>
                        <Select.Item value={AUTO_ADAPTER}>
                          <Select.ItemText>自动选择</Select.ItemText>
                          <Select.ItemIndicator>
                            <Check size={14} />
                          </Select.ItemIndicator>
                        </Select.Item>
                        {adapterOptions.map((ad) => (
                          <Select.Item key={ad} value={ad}>
                            <Select.ItemText>{ad}</Select.ItemText>
                            <Select.ItemIndicator>
                              <Check size={14} />
                            </Select.ItemIndicator>
                          </Select.Item>
                        ))}
                      </Select.Viewport>
                    </Select.Content>
                  </Select.Portal>
                </Select.Root>
              </div>
              <Row name="将声音传到平板">
                <button
                  className="switch"
                  role="switch"
                  aria-label="将声音传到平板"
                  aria-checked={streamAudio}
                  disabled={!cfg || savingCore}
                  onClick={() => setStreamAudio(!streamAudio)}
                >
                  <span />
                </button>
              </Row>
              <div className="explain">
                {streamAudio
                  ? '按 Win + Ctrl + V 选择播放设备。选 Steam Streaming Speakers 在平板播放，选电脑扬声器或耳机则在本机播放。'
                  : '仅在电脑播放，按 Win + Ctrl + V 选择扬声器或耳机。'}
                {h.running && cfg && cfg.streamAudio !== streamAudio && ' 保存后会重启核心，需重新连接。'}
              </div>
              <div className="core-inline">
                <div className="core-field">
                  <label>基础端口</label>
                  <input
                    value={port}
                    inputMode="numeric"
                    onChange={(e) => setPort(e.target.value.replace(/\D/g, '').slice(0, 5))}
                    aria-label="基础端口"
                  />
                </div>
                <button
                  className="secondary save-core-btn"
                  disabled={!cfg || savingCore || busy}
                  onClick={() => void saveCoreConfig()}
                >
                  {savingCore ? <LoaderCircle size={14} className="animate-spin" /> : '保存并应用'}
                </button>
              </div>
            </div>
            <Row name="SudoVDA 虚拟屏驱动">
              {driver?.installed ? (
                <span className="pill-good">已安装 {driver.version && 'v' + driver.version}</span>
              ) : (
                <button
                  className="secondary"
                  disabled={installingDriver || !driver?.bundled}
                  onClick={() => void installDriver()}
                >
                  {installingDriver ? (
                    <LoaderCircle size={13} className="animate-spin" />
                  ) : (
                    '安装驱动'
                  )}
                </button>
              )}
            </Row>
            <Row name="局域网防火墙">
              {firewall?.allowed ? (
                <span className="pill-good">
                  <ShieldCheck size={13} />
                  已放行
                </span>
              ) : (
                <button
                  className="secondary"
                  disabled={allowingFw || !h.bundled}
                  onClick={() => void allowFirewall()}
                >
                  {allowingFw ? (
                    <LoaderCircle size={13} className="animate-spin" />
                  ) : (
                    '放行防火墙'
                  )}
                </button>
              )}
            </Row>
            {legacy && (
              <div className="legacy-card">
                <div>
                  <strong>检测到旧版 Apollo 配置</strong>
                  <p>
                    含 {legacy.pairedCount} 台已配对设备
                    {legacy.adapterName ? ` · 显卡 ${legacy.adapterName}` : ''}
                    。导入后无需重新配对，且不会修改旧目录。
                  </p>
                </div>
                <button
                  className="secondary"
                  disabled={busy}
                  onClick={() => confirm('migrate', legacy)}
                >
                  <Download size={13} />
                  导入配置…
                </button>
              </div>
            )}
          </section>

          <h3>
            <Link2 />
            已配对设备 <small>{h.running ? `${clients.length} 台` : '核心未运行'}</small>
          </h3>
          <section>
            <button
              className="setting-row w-full"
              disabled={!h.running || !h.authenticated}
              onClick={() => {
                close()
                openPair()
              }}
            >
              配对新设备 / 管理已配对列表
              <Link2 size={15} />
            </button>
          </section>

          <h3>
            <Settings2 />
            通用
          </h3>
          <section>
            <Row name="外观">
              <div className="seg small">
                {(['system', 'light', 'dark'] as const).map((k, i) => {
                  const I = [MonitorCog, Sun, Moon][i]
                  return (
                    <button
                      key={k}
                      aria-pressed={p.theme === k}
                      onClick={() => change({ ...p, theme: k })}
                    >
                      <I size={14} />
                      {['系统', '浅色', '深色'][i]}
                    </button>
                  )
                })}
              </div>
            </Row>
            {(Object.keys(toggles) as Array<keyof typeof toggles>).map((k) => (
              <Row key={k} name={toggles[k]}>
                <button
                  className="switch"
                  role="switch"
                  aria-label={toggles[k]}
                  aria-checked={p[k]}
                  onClick={() => change({ ...p, [k]: !p[k] })}
                >
                  <span />
                </button>
              </Row>
            ))}
          </section>

          <h3>
            <Keyboard />
            全局快捷键
          </h3>
          <section>
            {['显示或隐藏控制中心', '切换扩展与复制', '恢复安全显示布局'].map((name, i) => (
              <Row name={name} key={i}>
                <button
                  className="key"
                  onBlur={() => listen(-1)}
                  onClick={() => listen(i)}
                  onKeyDown={(e) => {
                    if (listening !== i) return
                    e.preventDefault()
                    if (['Control', 'Alt', 'Shift', 'Meta'].includes(e.key)) return
                    if (e.key === 'Escape') {
                      listen(-1)
                      return
                    }
                    const parts = [
                      e.ctrlKey ? 'Ctrl' : '',
                      e.altKey ? 'Alt' : '',
                      e.shiftKey ? 'Shift' : '',
                      e.code.replace(/^Key|^Digit/, ''),
                    ].filter(Boolean)
                    const clear = ['Backspace', 'Delete'].includes(e.key)
                    if (!clear && ((!e.ctrlKey && !e.altKey) || e.metaKey)) {
                      notice('快捷键需要包含 Ctrl 或 Alt')
                      return
                    }
                    const keys = [...p.shortcuts]
                    keys[i] = clear ? '' : parts.join('+')
                    listen(-1)
                    void change({ ...p, shortcuts: keys })
                  }}
                >
                  {listening === i ? '按下组合键…' : p.shortcuts[i]?.split('+').join(' + ') || '未设置'}
                </button>
              </Row>
            ))}
          </section>
          <p className="note">{conflict || '点击快捷键后按下新的组合键，按退格键清除。'}</p>

          <h3>
            <ScrollText />
            诊断
          </h3>
          <section>
            <details
              onToggle={(e) => {
                if (e.currentTarget.open) invoke<string[]>('diagnostics').then(setLog)
              }}
            >
              <summary>
                查看运行日志
                <ChevronDown size={15} />
              </summary>
              <div className="logs">
                {[...session.events]
                  .reverse()
                  .concat(log)
                  .map((l, i) => (
                    <div key={i}>{l}</div>
                  ))}
                {!log.length && !session.events.length && '暂无日志'}
              </div>
            </details>
          </section>
          <div className="about">
            <Info size={14} />
            AirScreen 0.2.0 <span>一体化 Windows 无线副屏</span>
          </div>
        </div>
      </motion.aside>
    </motion.div>
  )
}
