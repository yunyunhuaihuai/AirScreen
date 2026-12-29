import { useEffect, useState, type FormEvent } from 'react'
import { invoke } from '@tauri-apps/api/core'
import { Link2, LoaderCircle, Monitor, Trash2, X } from 'lucide-react'
import type { CoreHost, PairedClient } from './layout'

type Props = {
  host: CoreHost
  close: () => void
  notice: (s: string) => void
}

export default function PairModal({ host, close, notice }: Props) {
  const [pin, setPin] = useState('')
  const [name, setName] = useState('')
  const [submitting, setSubmitting] = useState(false)
  const [clients, setClients] = useState<PairedClient[]>([])
  const [loading, setLoading] = useState(true)
  const [confirmClear, setConfirmClear] = useState(false)

  async function reload() {
    setLoading(true)
    try {
      const list = await invoke<PairedClient[]>('core_clients')
      setClients(list)
    } catch {
      setClients([])
    } finally {
      setLoading(false)
    }
  }

  useEffect(() => {
    void reload()
  }, [])

  async function submit(e: FormEvent) {
    e.preventDefault()
    if (submitting) return
    setSubmitting(true)
    try {
      const added = await invoke<PairedClient>('core_pair', {
        pin: pin.trim(),
        name: name.trim() || '移动设备',
      })
      setPin('')
      setName('')
      notice(`已成功配对「${added.name}」`)
      await reload()
    } catch (err) {
      notice(String(err))
    } finally {
      setSubmitting(false)
    }
  }

  async function removeOne(client: PairedClient) {
    try {
      await invoke('core_unpair', { uuid: client.uuid })
      notice(`已解绑「${client.name}」`)
      await reload()
    } catch (err) {
      notice(String(err))
    }
  }

  async function removeAll() {
    try {
      await invoke('core_unpair_all')
      setConfirmClear(false)
      notice('已清空全部已配对设备')
      await reload()
    } catch (err) {
      notice(String(err))
    }
  }

  return (
    <div className="overlay modal" onClick={close}>
      <section
        className="pair-modal"
        role="dialog"
        aria-modal="true"
        aria-label="配对与设备管理"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="pair-head">
          <h2>
            <Link2 size={18} />
            配对与设备管理
          </h2>
          <button className="icon" onClick={close} aria-label="关闭配对窗口">
            <X size={17} />
          </button>
        </div>

        <div className="host-banner">
          <Monitor size={15} />
          <span>
            主机 <strong>{host.hostName || '本机'}</strong>
            {host.ips.length > 0 && ` · ${host.ips[0]}`}
          </span>
          <small>在 Moonlight 点击此主机获取 4 位 PIN 码</small>
        </div>

        <form className="pair-form" onSubmit={submit} autoComplete="off">
          <div className="pair-inputs">
            <input
              name="pin"
              inputMode="numeric"
              maxLength={4}
              value={pin}
              onChange={(e) => setPin(e.target.value.replace(/\D/g, '').slice(0, 4))}
              placeholder="4 位 PIN 码"
              aria-label="PIN 码"
              autoFocus
              required
            />
            <input
              name="name"
              maxLength={56}
              value={name}
              onChange={(e) => setName(e.target.value)}
              placeholder="设备备注名（如 iPad Pro）"
              aria-label="设备名称"
              required
            />
            <button
              type="submit"
              className="primary pair-submit"
              disabled={submitting || pin.length !== 4 || !name.trim()}
            >
              {submitting ? <LoaderCircle size={15} className="animate-spin" /> : '配对'}
            </button>
          </div>
        </form>

        <div className="clients-head">
          <span>已配对设备（{clients.length}）</span>
          {clients.length > 1 &&
            (confirmClear ? (
              <div className="flex gap-2">
                <button className="secondary" onClick={() => setConfirmClear(false)}>
                  取消
                </button>
                <button className="secondary danger" onClick={removeAll}>
                  确认清空
                </button>
              </div>
            ) : (
              <button className="link-inline" onClick={() => setConfirmClear(true)}>
                全部解绑
              </button>
            ))}
        </div>

        <div className="clients-list">
          {loading ? (
            <div className="clients-empty">
              <LoaderCircle size={15} className="animate-spin" />
              读取已配对设备中…
            </div>
          ) : clients.length === 0 ? (
            <div className="clients-empty">暂无已配对设备，请在上方输入 Moonlight PIN 码完成配对</div>
          ) : (
            clients.map((c) => (
              <div className="client-row" key={c.uuid}>
                <i className={'dot ' + (c.connected ? 'on' : '')} />
                <div className="min-w-0">
                  <div className="client-name truncate">{c.name}</div>
                  <div className="client-sub">{c.connected ? '当前在线' : '离线'}</div>
                </div>
                <button
                  className="secondary ml-auto"
                  aria-label={`解绑 ${c.name}`}
                  onClick={() => void removeOne(c)}
                >
                  <Trash2 size={13} />
                  解绑
                </button>
              </div>
            ))
          )}
        </div>
      </section>
    </div>
  )
}
