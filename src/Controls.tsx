import * as Select from '@radix-ui/react-select'
import {
  Check,
  ChevronDown,
  Columns2,
  Copy,
  Monitor,
  RotateCw,
  Smartphone,
  Tablet,
  Power,
  LoaderCircle,
  TabletSmartphone,
} from 'lucide-react'
import { type Action, type Snapshot } from './layout'

type Props = { data: Snapshot; run: Action; busy: boolean; start: () => void }

export function Controls({ data, run, busy, start }: Props) {
  const { layout: l, host, session } = data
  const v = l.mobile != null ? l.screens[l.mobile] : null
  const extended = l.mode === 'extend',
    linked = extended || l.mode === 'clone'
  const lock = busy || !extended
  const phone = v && Math.max(v.width / v.height, v.height / v.width) > 1.88
  const portrait = v && v.height > v.width
  const DeviceIcon = v ? (phone ? Smartphone : Tablet) : TabletSmartphone
  const title = v ? session.name || '虚拟显示器' : session.name || '尚未连接副屏'
  const sub = v
    ? v.width + ' × ' + v.height + '  ·  ' + (v.hz ? v.hz + ' Hz' : '刷新率未知')
    : !host.bundled
      ? '内置串流核心文件缺失，请重新解压或安装 AirScreen'
      : !host.running
        ? host.conflictError || '点击右侧启动串流核心以等待 Moonlight 连接'
        : session.state === 'connecting'
          ? '正在等待虚拟显示器就绪'
          : session.state === 'streaming'
            ? '串流已连接，未检测到虚拟屏'
            : '在 Moonlight 中选择「Virtual Display」'
  const dpiNote = !v
    ? '连接虚拟屏后可用'
    : !extended
      ? '复制模式下与主屏共享缩放'
      : !v.scales.length
        ? '当前系统未提供独立缩放档位'
        : '调整副屏缩放'

  return (
    <div className="deck">
      <div className="summary flex items-center">
        <div className={'device-icon ' + (v ? 'active' : '')}>
          <DeviceIcon size={25} strokeWidth={1.75} className={v && !portrait ? '-rotate-90' : ''} />
        </div>
        <div className="min-w-0">
          <h2 className="truncate">{title}</h2>
          <p className="truncate">{sub}</p>
        </div>
        {!host.running && host.bundled && (
          <button className="primary ml-auto" disabled={busy} onClick={start}>
            {busy ? <LoaderCircle className="animate-spin" size={16} /> : <Power size={16} />}
            启动串流核心
          </button>
        )}
        {host.running && host.ips.length > 0 && (
          <span className="ip ml-auto" title={'局域网 IPv4 · ' + host.ips.join(' / ')}>
            <Monitor size={15} />
            {host.ips[0]}
          </span>
        )}
      </div>
      <div className="controls">
        <div>
          <label>显示模式</label>
          <div className="seg">
            <button
              aria-pressed={extended}
              disabled={busy || !linked}
              onClick={() => !extended && run('extend')}
            >
              <Columns2 size={17} />
              扩展
            </button>
            <button
              aria-pressed={l.mode === 'clone'}
              disabled={busy || !linked}
              onClick={() => extended && run('clone')}
            >
              <Copy size={16} />
              复制
            </button>
          </div>
        </div>
        <div title={dpiNote}>
          <label>Windows 缩放</label>
          <Select.Root
            disabled={lock || !v?.scales.length}
            value={extended && v?.scale ? String(v.scale) : ''}
            onValueChange={(n) => n && run('dpi' + n)}
          >
            <Select.Trigger className="field w-full justify-between" aria-label="Windows 缩放">
              <Select.Value placeholder={l.mode === 'clone' ? '与主屏共享' : '—'} />
              <Select.Icon>
                <ChevronDown size={16} />
              </Select.Icon>
            </Select.Trigger>
            <Select.Portal>
              <Select.Content position="popper" sideOffset={5} className="options">
                <Select.Viewport>
                  {v?.scales.map((n) => (
                    <Select.Item key={n} value={String(n)}>
                      <Select.ItemText>{n}%</Select.ItemText>
                      <Select.ItemIndicator>
                        <Check size={15} />
                      </Select.ItemIndicator>
                    </Select.Item>
                  ))}
                </Select.Viewport>
              </Select.Content>
            </Select.Portal>
          </Select.Root>
        </div>
        <div>
          <label>屏幕方向</label>
          <button
            className="field w-full"
            disabled={lock}
            onClick={() => run('rotate')}
            title={extended ? (portrait ? '切换至横屏' : '切换至竖屏') : '扩展模式下可旋转副屏'}
          >
            <RotateCw size={17} />
            {v ? (portrait ? '竖屏' : '横屏') : '旋转'}
          </button>
        </div>
      </div>
    </div>
  )
}
