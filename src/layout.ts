export type Box = { x: number; y: number; width: number; height: number }
export type Screen = Box & {
  key: string
  name: string
  primary: boolean
  physical: boolean
  internal: boolean
  mobile: boolean
  hz: number
  scale: number
  scales: number[]
  rotation: number
}
export type Layout = {
  screens: Screen[]
  mobile: number | null
  primary: number | null
  mode: 'extend' | 'clone' | 'unknown'
  revision: string
  warning: string
}
export type CoreHost = {
  bundled: boolean
  running: boolean
  version: string
  hostName: string
  port: number
  mgmtPort: number
  ips: string[]
  authenticated: boolean
  conflictError: string
  coreDir: string
  exe: string
}
export type Session = {
  state: string
  hint: string
  offerRestart: boolean
  offerCloseSession: boolean
  autoCloseInSec?: number | null
  name: string
  evidence: string
  events: string[]
}
export type Snapshot = { host: CoreHost; layout: Layout; session: Session }
export type Prefs = {
  theme: 'light' | 'dark' | 'system'
  startMinimized: boolean
  minimizeToTray: boolean
  autoStart: boolean
  autoStartCore: boolean
  autoCloseOnPauseSec: number | null
  shortcuts: string[]
}
export type PairedClient = {
  uuid: string
  name: string
  connected: boolean
}
export type CoreConfig = {
  streamAudio: boolean
  hostName: string
  adapterName: string
  port: number
  adapters: string[]
}
export type DriverStatus = {
  installed: boolean
  version: string
  bundled: boolean
}
export type FirewallStatus = {
  allowed: boolean
  exePath: string
}
export type LegacyApolloInfo = {
  configDir: string
  pairedCount: number
  adapterName: string
  hasCredentials: boolean
}
export type MigrationSummary = {
  pairedCount: number
  adapterName: string
  restarted: boolean
}
export const status: Record<string, string> = {
  waiting: '等待设备连接',
  connecting: '正在建立连接',
  streaming: '正在串流',
  paused: '串流已断开',
  ready: '虚拟屏已就绪',
  stopped: '串流核心未运行',
  missing: '核心文件缺失',
  error: '连接异常',
}
export type Action = (cmd: string, x?: number, y?: number) => Promise<void>
export function bounds(boxes: Box[]) {
  const x = Math.min(...boxes.map((b) => b.x)),
    y = Math.min(...boxes.map((b) => b.y))
  return {
    x,
    y,
    width: Math.max(...boxes.map((b) => b.x + b.width)) - x,
    height: Math.max(...boxes.map((b) => b.y + b.height)) - y,
  }
}
function overlaps(a: Box, b: Box) {
  return a.x < b.x + b.width && a.x + a.width > b.x && a.y < b.y + b.height && a.y + a.height > b.y
}
function align(value: number, start: number, span: number, length: number, tol: number) {
  const min = start - length + 96,
    max = start + span - 96
  const snaps = [start, Math.round(start + (span - length) / 2), start + span - length]
  const near = snaps.sort((a, b) => Math.abs(value - a) - Math.abs(value - b))[0]
  return Math.min(max, Math.max(min, Math.abs(value - near) < tol ? near : Math.round(value)))
}
// Project the preview onto reachable display edges; use only real desktop pixels.
export function snap(v: Box, others: Box[], tol: number): Box | undefined {
  const options: Box[] = []
  for (const a of others) {
    const x = align(v.x, a.x, a.width, v.width, tol),
      y = align(v.y, a.y, a.height, v.height, tol)
    options.push(
      { ...v, x: a.x - v.width, y },
      { ...v, x: a.x + a.width, y },
      { ...v, x, y: a.y - v.height },
      { ...v, x, y: a.y + a.height },
    )
  }
  const cost = (a: Box) => (a.x - v.x) ** 2 + (a.y - v.y) ** 2
  return options.filter((a) => !others.some((b) => overlaps(a, b))).sort((a, b) => cost(a) - cost(b))[0]
}
