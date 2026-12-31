// Development-only UI verification & screenshots via stubbed Tauri IPC.
// No test fixture is imported by the production entrypoint.
import { createServer } from 'node:http'
import { mkdir, readFile } from 'node:fs/promises'
import { chromium } from 'playwright-core'
import { strict as assert } from 'node:assert'

await mkdir('.work', { recursive: true })

const server = createServer(async (req, res) => {
  const name = req.url === '/' ? 'index.html' : req.url.slice(1)
  if (!/^assets\/index-[\w-]+\.(css|js)$|^index.html$/.test(name)) {
    res.writeHead(404)
    return res.end()
  }
  res.setHeader(
    'Content-Type',
    name.endsWith('js') ? 'text/javascript' : name.endsWith('css') ? 'text/css' : 'text/html',
  )
  res.end(await readFile('dist/' + name))
})
await new Promise((r) => server.listen(0, '127.0.0.1', r))
const browser = await chromium.launch({ channel: 'msedge', headless: true })

const primary = {
  key: 'p',
  primary: true,
  name: '主屏',
  internal: false,
  x: 0,
  y: 0,
  width: 2560,
  height: 1440,
}
const laptop = { key: 'l', internal: true, x: 2560, y: 360, width: 1920, height: 1080 }
const v = {
  key: 't',
  mobile: true,
  x: 200,
  y: 1440,
  width: 2360,
  height: 1640,
  hz: 60,
  scale: 200,
  scales: [100, 125, 150, 175, 200, 225, 250],
}

try {
  for (const [name, width, height, theme, scale, screens, mode] of [
    ['idle', 840, 580, 'light', 1, [primary, laptop], 'unknown'],
    ['three', 840, 580, 'light', 1, [primary, laptop, v], 'extend'],
    ['paused', 840, 580, 'light', 1, [primary, laptop, v], 'extend'],
    ['recovery', 710, 510, 'light', 1.25, [primary, laptop, v], 'extend'],
    [
      'dark',
      840,
      580,
      'dark',
      1,
      [
        { ...primary, internal: true },
        { ...v, x: -2360, y: 0 },
      ],
      'extend',
    ],
    [
      'phone',
      710,
      510,
      'light',
      1.25,
      [
        { ...primary, internal: true },
        { ...v, width: 1440, height: 3168, x: 2560, y: -570, hz: 120 },
      ],
      'extend',
    ],
    [
      'clone',
      900,
      620,
      'light',
      1.5,
      [primary, { ...v, width: 2560, height: 1440, x: 0, y: 0 }],
      'clone',
    ],
  ]) {
    const page = await browser.newPage({ viewport: { width, height }, deviceScaleFactor: scale })
    const errors = []
    page.on('pageerror', (e) => errors.push(String(e)))
    const idle = name === 'idle',
      mobile = idle ? null : screens.length - 1
    const prefs = {
      theme,
      startMinimized: false,
      minimizeToTray: true,
      autoStart: false,
      autoStartCore: true,
      autoCloseOnPauseSec: 10,
      shortcuts: ['Ctrl+Alt+F9', 'Ctrl+Alt+F10', 'Ctrl+Alt+Shift+F11'],
    }
    const snapshot = {
      layout: { mode, screens, primary: 0, mobile, revision: 'test', warning: '' },
      host: {
        bundled: true,
        running: !idle,
        version: '0.4.7-alpha.1',
        hostName: 'AirScreen-PC',
        port: 47989,
        mgmtPort: 47990,
        ips: ['192.168.1.10'],
        authenticated: !idle,
        conflictError: '',
        coreDir: 'C:\\Tools\\AirScreen\\core',
        exe: 'C:\\Tools\\AirScreen\\core\\airscreen-core.exe',
      },
      session: {
        name: idle ? '' : 'iPad Pro',
        state: idle ? 'stopped' : 'streaming',
        hint: '',
        offerRestart: false,
        offerCloseSession: false,
        autoCloseInSec: null,
        evidence: '内置核心接口',
        events: [],
      },
    }
    if (name === 'paused') {
      Object.assign(snapshot.session, {
        state: 'paused',
        hint: '串流已暂停，将在 7 秒后自动释放虚拟屏',
        offerRestart: false,
        offerCloseSession: true,
        autoCloseInSec: 7,
      })
    } else if (name === 'recovery') {
      Object.assign(snapshot.session, {
        state: 'error',
        hint: '串流可能仍在传主屏',
        offerRestart: true,
        offerCloseSession: true,
      })
    }

    await page.addInitScript(
      (payload) => {
        window.calls = []
        window.ipcLog = []
        let clients = [
          { uuid: 'u1', name: 'iPad Pro', connected: true },
          { uuid: 'u2', name: 'OnePlus 13', connected: false },
        ]
        window.__TAURI_INTERNALS__ = {
          transformCallback: () => 1,
          metadata: { currentWindow: { label: 'main' } },
          invoke: async (c, a) => {
            window.ipcLog.push([c, a])
            if (c === 'boot') return payload
            if (c === 'act') {
              window.calls.push(a)
              return a.cmd === 'close_session' ? '已结束当前虚拟屏会话' : ''
            }
            if (c === 'core_clients') return clients
            if (c === 'core_pair') {
              const added = { uuid: 'u3', name: a.name, connected: false }
              clients = [...clients, added]
              return added
            }
            if (c === 'core_unpair') {
              clients = clients.filter((x) => x.uuid !== a.uuid)
              return null
            }
            if (c === 'core_get_config') {
              return {
                hostName: 'AirScreen-PC',
                streamAudio: true,
                adapterName: 'NVIDIA GeForce GTX 1650 Ti',
                port: 47989,
                adapters: ['NVIDIA GeForce GTX 1650 Ti', 'Intel(R) UHD Graphics'],
              }
            }
            if (c === 'driver_status') {
              return { installed: true, version: '1.10.9.289', bundled: true }
            }
            if (c === 'firewall_status') {
              return { allowed: false, exePath: 'C:\\Tools\\AirScreen\\core\\airscreen-core.exe' }
            }
            if (c === 'legacy_detect') {
              return {
                configDir: 'C:\\Tools\\Apollo\\config',
                pairedCount: 2,
                adapterName: 'NVIDIA GeForce GTX 1650 Ti',
                hasCredentials: true,
              }
            }
            return 1
          },
        }
      },
      { snapshot, prefs, conflict: '' },
    )

    await page.goto('http://127.0.0.1:' + server.address().port)
    await page.waitForSelector('.deck', { timeout: 4000 })
    await page.waitForTimeout(420)
    const shot = async (n) => page.screenshot({ path: '.work/' + n + '.png' })
    await shot(name)

    if (name === 'idle') {
      await page.getByRole('button', { name: '设置', exact: true }).click()
      await page.waitForTimeout(360)
      const drawerText = await page.getByRole('dialog', { name: '设置' }).innerText()
      assert.doesNotMatch(drawerText, /打开 Apollo 管理页面/)
      assert.doesNotMatch(drawerText, /授权读取在线客户端/)
      assert.match(drawerText, /NVIDIA GeForce GTX 1650 Ti/)
      assert.match(drawerText, /暂停后自动释放虚拟屏/)
      assert.match(drawerText, /SudoVDA 虚拟屏驱动/)
      assert.match(drawerText, /局域网防火墙/)
      assert.match(drawerText, /检测到旧版 Apollo 配置/)
      await shot('settings')
      await page.getByRole('combobox', { name: '暂停后自动释放虚拟屏' }).click()
      await page.getByRole('option', { name: '30 秒' }).click()
      assert.equal(
        await page.evaluate(() => window.ipcLog.find(([c]) => c === 'save')[1].prefs.autoCloseOnPauseSec),
        30,
      )
      const audio = page.getByRole('switch', { name: '将声音传到平板' })
      assert.equal(await audio.getAttribute('aria-checked'), 'true')
      await audio.click()
      await page.getByRole('button', { name: '保存并应用' }).click()
      assert.equal(
        await page.evaluate(() => window.ipcLog.find(([c]) => c === 'core_save_config')[1].patch.streamAudio),
        false,
      )
    } else if (name === 'paused') {
      const hintBar = page.locator('.hint-bar')
      assert.match(await hintBar.innerText(), /将在 7 秒后自动释放虚拟屏/)
      await hintBar.getByRole('button', { name: '立即释放' }).click()
      await page.waitForSelector('.toast')
      assert.deepEqual(
        await page.evaluate(() => window.calls.map((a) => a.cmd)),
        ['close_session'],
      )
    } else if (name === 'recovery') {
      await page.getByRole('button', { name: '结束当前会话' }).click()
      await page.waitForSelector('.toast')
      assert.deepEqual(
        await page.evaluate(() => window.calls.map((a) => a.cmd)),
        ['close_session'],
      )
      await page.getByRole('button', { name: '重启核心…' }).click()
      const modal = page.getByRole('alertdialog')
      assert.match(await modal.innerText(), /重启内置串流核心/)
      await shot('confirm-recovery')
      await modal.getByRole('button', { name: '取消' }).click()
      assert.equal(await page.evaluate(() => window.calls.length), 1)
      await page.getByRole('button', { name: '重启核心…' }).click()
      await modal.getByRole('button', { name: '重启', exact: true }).click()
      assert.deepEqual(
        await page.evaluate(() => window.calls.map((a) => a.cmd)),
        ['close_session', 'restart'],
      )
    } else if (name === 'three') {
      // Test native PIN pairing modal & paired clients list
      await page.getByRole('button', { name: '配对设备' }).click()
      const pairDlg = page.getByRole('dialog', { name: '配对与设备管理' })
      await pairDlg.waitFor()
      await shot('pair-modal')
      await pairDlg.getByLabel('PIN 码').fill('4829')
      await pairDlg.getByLabel('设备名称').fill('Xiaomi Pad')
      await pairDlg.getByRole('button', { name: '配对', exact: true }).click()
      await pairDlg.getByText('Xiaomi Pad').waitFor()
      const pairCalls = await page.evaluate(() =>
        window.ipcLog.filter(([c]) => c === 'core_pair').map(([, a]) => a),
      )
      assert.deepEqual(pairCalls, [{ pin: '4829', name: 'Xiaomi Pad' }])
      await pairDlg.getByRole('button', { name: '关闭配对窗口' }).click()

      // Test drag & DPI controls
      const b = await page.locator('.movable').boundingBox()
      await page.mouse.move(b.x + b.width / 2, b.y + b.height / 2)
      await page.mouse.down()
      await page.mouse.move(90, 164, { steps: 9 })
      await page.waitForTimeout(200)
      await shot('drag')
      await page.mouse.up()
      await page.waitForTimeout(100)
      const calls = await page.evaluate(() => window.calls)
      assert.equal(calls[0].cmd, 'move')
      assert.equal(calls[0].x, -2360)
      await page.locator('.field').first().click()
      await page.waitForTimeout(180)
      await shot('dpi')
      await page.getByRole('option', { name: '175%' }).click()
      assert.equal(await page.evaluate(() => window.calls.at(-1).cmd), 'dpi175')
    }

    assert.deepEqual(errors, [], `unexpected page errors in ${name}: ${errors.join('; ')}`)
    await page.close()
    console.log('OK', name)
  }
} finally {
  await browser.close()
  server.close()
}
